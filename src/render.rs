use crate::document::{Background, HEIGHT, Hatch, ImportedTextStyle, Item, Page, Point, RasterPlacement, Shape, TextAlignment, WIDTH, rotate_bounds};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use fontdue::{Font, FontSettings, layout::{CoordinateSystem, HorizontalAlign, Layout, TextStyle}};
use std::{cell::{Cell, RefCell}, collections::HashMap, io::Cursor, path::Path, rc::Rc, sync::{Arc, Weak}};
use tiny_skia::{
    Color, FilterQuality, LineCap, LineJoin, Paint, PathBuilder, Pixmap, PixmapPaint,
    PremultipliedColorU8, Rect, Stroke, Transform,
};

#[path = "instrument_art.rs"]
mod instrument_art;

const ORBIT: &[u8] = include_bytes!("../assets/fonds/orbite.png");
const STELLAR: &[u8] = include_bytes!("../assets/fonds/navigation-stellaire.png");
const GUIDE: [u8; 3] = [170, 190, 215];
const LIGHT_GUIDE: [u8; 3] = [216, 228, 242];
const BLUE: [u8; 3] = [178, 196, 218];
const RED_MARGIN: [u8; 3] = [224, 159, 151];
const GRAPHITE: [u8; 3] = [60, 85, 118];

pub struct Renderer {
    font: Option<Rc<Font>>,
    text_fonts: RefCell<HashMap<&'static str, Option<Rc<Font>>>>,
    orbit: Pixmap,
    stellar: Pixmap,
    raster_cache: RefCell<RasterCache>,
    pub smooth_ink: Cell<bool>,
    pub grid_settings: Cell<(usize,[u8;3])>,
    pub hatch_spacing: Cell<usize>,
}

#[derive(Clone, Copy)]
pub struct View {
    pub origin: Point,
    pub extent: Point,
    scale: f32,
    pixels: (u32, u32),
}

impl View {
    pub(crate) fn new(origin: Point, extent: Point, scale: f32, pixels: (u32, u32)) -> Self {
        Self { origin, extent, scale, pixels }
    }

    pub fn standard(width: u32) -> Self {
        Self::new(point(0.0, 0.0), point(WIDTH as f32, HEIGHT as f32), width as f32 / WIDTH as f32,
            (width, (width * HEIGHT / WIDTH).max(1)))
    }

    pub fn zoom(self, factor: f32) -> Self {
        let extent = point(self.extent.x / factor, self.extent.y / factor);
        let shift = self.extent - extent;
        Self::new(self.origin.offset(point(shift.x * 0.5, shift.y * 0.5)), extent, self.scale * factor, self.pixels)
    }

    pub fn preview_density(mut self) -> Self {
        self.scale = self.scale.min(800.0 / self.extent.x.max(self.extent.y));
        self
    }

    pub fn point(self, x: f32, y: f32) -> Point {
        self.origin.offset(point(x * self.extent.x, y * self.extent.y))
    }
}

#[derive(Default)]
struct RasterCache {
    images: HashMap<usize, (Weak<str>, Rc<Pixmap>)>,
    bytes: usize,
}

#[derive(Clone, Copy)]
struct RunInk {
    start: usize,
    color: [u8; 3],
    underline: bool,
}

pub struct TextLayout {
    layout: Layout<RunInk>,
    fonts: Vec<Rc<Font>>,
    scale: f32,
    size: f32,
    length: usize,
}

pub struct PositionedEdit {
    words: Vec<(usize, usize, Point, TextLayout)>,
}

impl PositionedEdit {
    pub fn hit(&self, point: Point) -> usize {
        self.words.iter().min_by(|a, b| {
            let distance = |(_, _, origin, layout): &(usize, usize, Point, TextLayout)| {
                let local = point - *origin;
                let dimensions = layout.dimensions();
                let dx = local.x.clamp(0.0, dimensions.x) - local.x;
                let dy = local.y.clamp(0.0, dimensions.y) - local.y;
                dx * dx + dy * dy * 16.0
            };
            distance(a).total_cmp(&distance(b))
        }).map_or(0, |(start, end, origin, layout)| {
            (start + layout.hit(point - *origin)).min(*end)
        })
    }

    pub fn caret(&self, offset: usize) -> [Point; 2] {
        self.words.iter().find(|(_, end, _, _)| offset <= *end).or_else(|| self.words.last())
            .map_or([Point::default(); 2], |(start, end, origin, layout)| {
                layout.caret(offset.clamp(*start, *end) - start).map(|p| p.offset(*origin))
            })
    }

    pub fn highlights(&self, a: usize, b: usize) -> Vec<[Point; 2]> {
        self.words.iter().filter(|(start, end, _, _)| a < *end && b > *start)
            .flat_map(|(start, end, origin, layout)| {
                layout.highlights(a.saturating_sub(*start), b.min(*end) - start)
                    .into_iter().map(|points| points.map(|p| p.offset(*origin)))
            }).collect()
    }
}

impl TextLayout {
    fn lines(&self) -> impl Iterator<Item = (fontdue::layout::LinePosition, &[fontdue::layout::GlyphPosition<RunInk>])> {
        self.layout.lines().into_iter().flatten().filter_map(|line| {
            self.layout.glyphs().get(line.glyph_start..=line.glyph_end).map(|glyphs| (*line, glyphs))
        })
    }

    fn sides(&self, glyph: &fontdue::layout::GlyphPosition<RunInk>) -> (f32, f32) {
        let metrics = self.fonts[glyph.font_index].metrics_indexed(glyph.key.glyph_index, glyph.key.px);
        let x = glyph.x - metrics.xmin as f32;
        (x, x + metrics.advance_width.ceil())
    }

    fn byte(glyph: &fontdue::layout::GlyphPosition<RunInk>) -> usize {
        glyph.user_data.start + glyph.byte_offset
    }

    pub fn dimensions(&self) -> Point {
        let right = self.layout.glyphs().iter().map(|glyph| {
            self.sides(glyph).1.max(glyph.x + glyph.width as f32)
        }).fold(0.0, f32::max);
        point(right / self.scale, (self.layout.height() / self.scale).max(self.size * 1.15))
    }

    pub fn caret(&self, offset: usize) -> [Point; 2] {
        let mut mark = [Point::default(), point(0.0, self.size * 1.15)];
        for (line, glyphs) in self.lines() {
            let at = glyphs.iter().find(|glyph| Self::byte(glyph) >= offset);
            let x = at.map(|glyph| self.sides(glyph).0)
                .unwrap_or_else(|| self.sides(glyphs.last().unwrap()).1);
            let top = line.baseline_y - line.max_ascent;
            mark = [point(x, top), point(x, line.baseline_y - line.min_descent)]
                .map(|p| point(p.x / self.scale, p.y / self.scale));
            if at.is_some() { break; }
            if glyphs.last().is_some_and(|glyph| glyph.parent == '\n') {
                mark = [point(0.0, top + line.max_new_line_size), point(0.0, top + 2.0 * line.max_new_line_size)]
                    .map(|p| point(p.x / self.scale, p.y / self.scale));
            }
        }
        mark
    }

    pub fn highlights(&self, a: usize, b: usize) -> Vec<[Point; 2]> {
        self.lines().filter_map(|(line, glyphs)| {
            let mut selected = glyphs.iter().filter(|glyph| (a..b).contains(&Self::byte(glyph)));
            let first = selected.next()?;
            let last = selected.last().unwrap_or(first);
            let left = self.sides(first).0;
            let right = self.sides(last).1.max(left + 3.0);
            Some([point(left, line.baseline_y - line.max_ascent), point(right, line.baseline_y - line.min_descent)]
                .map(|p| point(p.x / self.scale, p.y / self.scale)))
        }).collect()
    }

    pub fn hit(&self, local: Point) -> usize {
        let x = local.x * self.scale;
        let y = local.y * self.scale;
        for (line, glyphs) in self.lines() {
            if y > line.baseline_y - line.max_ascent + line.max_new_line_size.max(self.size * self.scale) { continue; }
            for glyph in glyphs {
                let (left, right) = self.sides(glyph);
                if x < (left + right) * 0.5 || glyph.parent == '\n' { return Self::byte(glyph); }
            }
            let last = glyphs.last().unwrap();
            return Self::byte(last) + last.parent.len_utf8();
        }
        self.length
    }
}

impl Renderer {
    pub fn new() -> Self {
        Self {
            font: system_font().map(Rc::new),
            text_fonts: RefCell::new(HashMap::new()),
            orbit: Pixmap::decode_png(ORBIT).expect("fond Orbite"),
            stellar: Pixmap::decode_png(STELLAR).expect("fond Navigation stellaire"),
            raster_cache: RefCell::default(),
            smooth_ink: Cell::new(true),
            grid_settings: Cell::new((54, GUIDE)),
            hatch_spacing: Cell::new(32),
        }
    }

    pub fn draw_wheel(&self, names: &[String]) -> Pixmap {
        use std::f32::consts::{FRAC_PI_2, TAU};
        use tiny_skia::{Color, GradientStop, RadialGradient, SpreadMode};
        const SIZE: u32 = 720;
        const COLORS: [[u8; 3]; 8] = [[99,180,236],[91,196,177],[239,187,115],[176,154,231],
            [107,207,225],[155,197,122],[235,148,177],[146,173,228]];
        let size = SIZE as f32;
        let center = size * 0.5;
        let radius = center - 7.0;
        let mut canvas = Canvas::new(View::new(point(0.0, 0.0), point(size, size), 1.0, (SIZE, SIZE)));
        canvas.dot(point(center, center), radius + 1.0, paint([192,221,240], 255));
        if names.is_empty() {
            canvas.dot(point(center, center), radius - 3.0, paint([235,246,254], 255));
            for index in 0..55 {
                let angle = index as f32 * 2.399_96;
                let r = ((index * 67 % 523) as f32 / 523.0).sqrt() * (radius - 12.0);
                let at = point(center + r * angle.cos(), center + r * angle.sin());
                canvas.dot(at, if index % 8 == 0 { 1.8 } else { 0.8 }, paint([104, 173, 221], 185));
            }
        }
        let piece = TAU / names.len().max(1) as f32;
        for (index, label) in names.iter().enumerate() {
            let from = -FRAC_PI_2 + index as f32 * piece;
            let steps = ((piece * 32.0).ceil() as usize).max(3);
            let mut path = PathBuilder::new();
            path.move_to(center, center);
            for step in 0..=steps {
                let angle = from + piece * step as f32 / steps as f32;
                path.line_to(center + (radius - 3.0) * angle.cos(), center + (radius - 3.0) * angle.sin());
            }
            path.close();
            if let Some(path) = path.finish() {
                let [r, g, b] = COLORS[index % COLORS.len()];
                let tint = |white: f32| {
                    let mix = |channel: u8| (f32::from(channel) + (255.0 - f32::from(channel)) * white) as u8;
                    Color::from_rgba8(mix(r), mix(g), mix(b), 255)
                };
                let mut shade = Paint { anti_alias: true, ..Default::default() };
                if let Some(shader) = RadialGradient::new(
                    tiny_skia::Point::from_xy(center, center), tiny_skia::Point::from_xy(center, center),
                    radius, vec![
                        GradientStop::new(0.0, tint(0.87)),
                        GradientStop::new(0.49, tint(0.60)),
                        GradientStop::new(0.77, tint(0.36)),
                        GradientStop::new(0.89, tint(0.16)),
                        GradientStop::new(0.95, tint(0.43)),
                        GradientStop::new(1.0, tint(0.09)),
                    ], SpreadMode::Pad, Transform::identity(),
                ) { shade.shader = shader; }
                canvas.pixmap.fill_path(&path, &shade, tiny_skia::FillRule::Winding, Transform::identity(), None);
            }

            let polar = |angle: f32, radius: f32| point(center + radius * angle.cos(), center + radius * angle.sin());
            canvas.polyline(&[polar(from, 39.0), polar(from, radius - 7.0)], paint([255, 255, 255], 224), 1.5);
            for (relative_radius, opacity) in [(0.49, 78), (0.59, 71), (0.86, 142), (0.934, 219)] {
                let band: Vec<_> = (0..=steps).map(|step| {
                    let travel = step as f32 / steps as f32;
                    polar(from + (0.07 + 0.86 * travel) * piece, radius * relative_radius)
                }).collect();
                canvas.polyline(&band, paint([255, 255, 255], opacity), 1.3);
            }
            if names.len() <= 64 {
                let (text, font_size, label_radius) = self.wheel_label(label, names.len(), radius);
                let width = (self.text_width(&text, font_size) + 4.0).ceil().max(5.0) as u32;
                let height = (font_size * 1.4).ceil() as u32;
                let extent = point(width as f32, height as f32);
                let mut stamp = Canvas::new(View::new(point(0.0,0.0), extent, 1.0, (width, height)));
                self.text(&mut stamp, point(1.0, 0.0), &text, [23, 47, 74], font_size);
                let angle = from + piece * 0.5;
                let text_angle = if angle.cos() < 0.0 { angle + std::f32::consts::PI } else { angle };
                let (sprite, at, _) = rotate_sprite(&stamp.pixmap, point(-extent.x / 2.0, -extent.y / 2.0),
                    extent, point(0.0, 0.0), text_angle);
                let x = center + label_radius * angle.cos() + at.x;
                let y = center + label_radius * angle.sin() + at.y;
                canvas.pixmap.draw_pixmap(x.round() as i32, y.round() as i32, sprite.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
            }
        }
        let hub = point(center, center);
        canvas.dot(hub, 37.0, paint([173, 213, 237], 255));
        canvas.dot(hub, 34.0, paint([243, 249, 253], 255));
        canvas.dot(hub, 29.0, paint([189, 221, 241], 255));
        canvas.dot(hub, 22.0, paint([72, 152, 205], 255));
        canvas.dot(hub, 16.0, paint([155, 227, 252], 255));
        canvas.dot(hub, 10.0, paint([242, 253, 255], 255));
        canvas.pixmap
    }

    fn wheel_label(&self, name: &str, sectors: usize, radius: f32) -> (String, f32, f32) {
        let outer = radius * 0.88;
        let clearance = 44.0;
        let slope = if sectors > 2 { 0.72 / (std::f32::consts::PI / sectors as f32).tan() } else { 0.0 };
        let units = self.text_width(name, 1.0).max(0.1);
        let font_size = (1040.0 / sectors as f32).min(37.0)
            .min((outer - clearance - 6.0) / units)
            .min((outer - 6.0) / (units + slope))
            .max(8.5);
        let inner = clearance.max(slope * font_size);
        let budget = (outer - inner - 6.0).max(0.0);
        let mut text = name.to_owned();
        if self.text_width(name, font_size) > budget {
            let suffix_width = self.text_width("…", font_size);
            while self.text_width(&text, font_size) + suffix_width > budget && text.pop().is_some() {}
            text.push('…');
        }
        let half = self.text_width(&text, font_size) * 0.5;
        let text_center = (radius * 0.64).min(outer - half).max(inner + half);
        (text, font_size, text_center)
    }

    pub fn text_width(&self, text: &str, size: f32) -> f32 {
        text.lines().map(|line| self.font.as_ref().map_or_else(
            || line.chars().count() as f32 * size * 0.6,
            |font| line.chars().map(|c| font.metrics(c, size).advance_width).sum(),
        )).fold(0.0, f32::max)
    }

    pub fn paper(&self, background: Background, image: Option<&str>, width: u32) -> Pixmap {
        self.paper_view(background, image, View::standard(width))
    }

    pub fn paper_view(&self, background: Background, image: Option<&str>, view: View) -> Pixmap {
        let mut canvas = Canvas::new(view);
        canvas.pixmap.fill(Color::WHITE);
        if let Some(encoded) = image
            && let Ok(decoded) = STANDARD.decode(encoded)
            && let Ok(pixmap) = decode_image(&decoded)
        {
            let fit = (WIDTH as f32 / pixmap.width() as f32)
                .min(HEIGHT as f32 / pixmap.height() as f32);
            let x = (WIDTH as f32 - pixmap.width() as f32 * fit) / 2.0;
            let y = (HEIGHT as f32 - pixmap.height() as f32 * fit) / 2.0;
            canvas.image(&pixmap, x, y, fit, fit);
            return canvas.pixmap;
        }

        match background {
            Background::Orbit | Background::StellarNavigation => {
                let art = if background == Background::Orbit { &self.orbit } else { &self.stellar };
                canvas.image(art, 0.0, 0.0, WIDTH as f32 / art.width() as f32, HEIGHT as f32 / art.height() as f32);
            }
            _ => self.paper_marks(background, |mark| match mark {
                PaperMark::Line(a, b, color, width) => canvas.line(a, b, color, width),
                PaperMark::Dot(at, radius, color) => canvas.dot(at, radius, paint(color, 255)),
                PaperMark::Label(at, text, color, size) => self.text(&mut canvas, at, &text, color, size),
            }),
        }
        canvas.pixmap
    }

    pub(crate) fn paper_marks(&self, background: Background, mut mark: impl FnMut(PaperMark)) {
        match background {
            Background::White | Background::Orbit | Background::StellarNavigation => {}
            Background::Dots => {
                for y in (22..HEIGHT).step_by(30) {
                    for x in (22..WIDTH).step_by(30) {
                        mark(PaperMark::Dot(point(x as f32, y as f32), 1.65, GUIDE));
                    }
                }
            }
            Background::Grid => {
                let (spacing, color) = self.grid_settings.get();
                let pale = color.map(|value| ((u16::from(value) + 255) / 2) as u8);
                paper_grid(&mut mark, spacing, pale, color);
            }
            Background::Millimeter => paper_grid(&mut mark, 9, [227, 235, 246], GUIDE),
            Background::Lines => {
                for y in (65..HEIGHT).step_by(38) {
                    paper_horizontal(&mut mark, y as f32, BLUE, 1.5);
                }
                paper_vertical(&mut mark, 112.0, RED_MARGIN, 1.8);
            }
            Background::Seyes => {
                for y in (48..HEIGHT).step_by(9) {
                    let major = (y - 48) % 36 == 0;
                    paper_horizontal(&mut mark, y as f32, if major { BLUE } else { [220, 227, 241] },
                        if major { 1.6 } else { 0.85 });
                }
                let margin = 232;
                for x in (margin..WIDTH).step_by(36) {
                    paper_vertical(&mut mark, x as f32, [211, 221, 237], 1.0);
                }
                paper_vertical(&mut mark, margin as f32, [222, 42, 52], 2.3);
            }
            Background::Axes => paper_axes(&mut mark),
            Background::Isometric => {
                let height = HEIGHT as f32;
                let dx = height / 3.0_f32.sqrt();
                for x in (-480..1930).step_by(38) {
                    let x = x as f32;
                    paper_line(&mut mark, point(x, 0.0), point(x - dx, height), LIGHT_GUIDE, 1.15);
                    paper_line(&mut mark, point(x, 0.0), point(x + dx, height), LIGHT_GUIDE, 1.15);
                }
                for y in (0..HEIGHT).step_by(33) {
                    paper_horizontal(&mut mark, y as f32, LIGHT_GUIDE, 1.15);
                }
            }
            Background::Music => {
                for y in (105..HEIGHT - 80).step_by(150) {
                    for line in 0..5 {
                        let line_y = (y + 13 * line) as f32;
                        paper_line(&mut mark, point(74.0, line_y), point(WIDTH as f32 - 74.0, line_y), GRAPHITE, 1.6);
                    }
                }
            }
        }
    }

    pub fn page_bounds(&self, page: &Page) -> [Point; 2] {
        let legacy_extent = || page.items.iter().find_map(|item| match item.unrotated() {
            Item::Raster { placement: Some(placement), .. }
                if placement.viewport[0].x < placement.viewport[1].x
                    && placement.viewport[0].y < placement.viewport[1].y => Some(placement.viewport),
            _ => None,
        });
        let [mut min, mut max] = page.source_extent.or_else(legacy_extent)
            .unwrap_or([point(0.0, 0.0), point(WIDTH as f32, HEIGHT as f32)]);
        for item in page.items.iter() {
            let (a, b) = item.bounds(|text, size| self.text_width(text, size));
            let pad = match item {
                Item::Stroke { width, .. } | Item::Shape { width, .. } | Item::Vector { width, .. } => width / 2.0,
                _ => 0.0,
            };
            min.x = min.x.min(a.x - pad);
            min.y = min.y.min(a.y - pad);
            max.x = max.x.max(b.x + pad);
            max.y = max.y.max(b.y + pad);
        }
        [min, max]
    }

    pub fn fit_page(&self, page: &Page, logical: Point, density: f32, anchor_left: bool) -> View {
        let [min, max] = self.page_bounds(page);
        let span = max - min;
        let fit = (logical.x / span.x).min(logical.y / span.y);
        let extent = point(logical.x / fit, logical.y / fit);
        let left = if anchor_left { min.x } else { min.x - (extent.x - span.x) * 0.5 };
        let pixels = ((logical.x * density).round().max(1.0) as u32, (logical.y * density).round().max(1.0) as u32);
        View::new(point(left, min.y), extent, fit * density, pixels)
    }

    pub fn layer(&self, items: &[Item], view: View) -> Pixmap {
        self.layer_except(items, view, None)
    }

    pub fn layer_projected(&self, items: &[Item], view: View, revealed: &std::collections::HashSet<usize>,
                           placed: &std::collections::BTreeMap<usize, Point>) -> Pixmap {
        let mut canvas = Canvas::new(view);
        for (index, item) in items.iter().enumerate() {
            if !revealed.contains(&index) && !placed.contains_key(&index) {
                self.items(&mut canvas, std::slice::from_ref(item));
            }
        }
        for (&index, &shift) in placed {
            if let Some(item) = items.get(index) {
                let mut item = item.clone();
                item.translate(shift);
                self.items(&mut canvas, std::slice::from_ref(&item));
            }
        }
        canvas.pixmap
    }

    pub fn layer_except(&self, items: &[Item], view: View, excluded: Option<usize>) -> Pixmap {
        let mut canvas = Canvas::new(view);
        if let Some(index) = excluded.filter(|&index| index < items.len()) {
            self.items(&mut canvas, &items[..index]);
            self.items(&mut canvas, &items[index + 1..]);
        } else {
            self.items(&mut canvas, items);
        }
        canvas.pixmap
    }

    pub fn sprite(&self, item: &Item, view: View) -> (Pixmap, Point, Point) {
        self.item_sprite(item, view, false)
    }

    pub fn draft_sprite(&self, item: &Item, view: View) -> (Pixmap, Point, Point) {
        self.item_sprite(item, view, true)
    }

    fn item_sprite(&self, item: &Item, view: View, clip_to_view: bool) -> (Pixmap, Point, Point) {
        let (mut min, mut max) = item.bounds(|text, size| self.text_width(text, size));
        let pad = match item.unrotated() {
            Item::Stroke { width, .. } => 28.0 + width * 2.0,
            Item::Shape { width, .. } | Item::Vector { width, .. } => 72.0 + width * 2.0,
            Item::Text { size, .. } => 24.0 + size,
            _ => 18.0,
        };
        min = min - point(pad, pad);
        max = max.offset(point(pad, pad));
        // Keep the sprite on the same pixel grid as the static content.
        let mut left = ((min.x - view.origin.x) * view.scale).floor();
        let mut top = ((min.y - view.origin.y) * view.scale).floor();
        let mut right = ((max.x - view.origin.x) * view.scale).ceil();
        let mut bottom = ((max.y - view.origin.y) * view.scale).ceil();
        if clip_to_view {
            left = left.clamp(0.0, view.pixels.0.saturating_sub(1) as f32);
            top = top.clamp(0.0, view.pixels.1.saturating_sub(1) as f32);
            right = right.min(view.pixels.0 as f32);
            bottom = bottom.min(view.pixels.1 as f32);
        }
        let width = (right - left).clamp(1.0, 4096.0) as u32;
        let height = (bottom - top).clamp(1.0, 4096.0) as u32;
        let origin = view.origin.offset(point(left / view.scale, top / view.scale));
        let size = point(width as f32 / view.scale, height as f32 / view.scale);
        let sprite = View::new(origin, size, view.scale, (width, height));
        let image = self.layer(std::slice::from_ref(item), sprite);
        (image, origin - view.origin, size)
    }

    pub fn composite(&self, page: &Page, width: u32) -> Pixmap {
        let view = self.fit_page(page, point(width as f32, (width * HEIGHT / WIDTH).max(1) as f32), 1.0, false);
        let mut canvas = Canvas {
            pixmap: self.paper_view(page.background, page.image.as_deref(), view),
            scale: view.scale,
            origin: view.origin,
        };
        self.items(&mut canvas, &page.items);
        canvas.pixmap
    }

    fn items(&self, canvas: &mut Canvas, items: &[Item]) {
        for item in items {
            match item {
                Item::Stroke { points, color, width, marker } => {
                    let ink = paint(*color, if *marker { 82 } else { 255 });
                    if let [point] = points.as_slice() {
                        canvas.dot(*point, width / 2.0, ink);
                    } else if self.smooth_ink.get() && points.len() > 2 {
                        canvas.smooth_stroke(points, ink, *width);
                    } else {
                        canvas.polyline(points, ink, *width);
                    }
                }
                Item::Shape { shape, start, end, color, width, fill, hatch } => {
                    self.shape(canvas, *shape, *start, *end, *color, *width, *fill, *hatch);
                }
                Item::Vector { points, stroke: [r, g, b, alpha], width, fill, outline } => {
                    let mut path = PathBuilder::new();
                    for contour in outline.contours(points) {
                        if let Some((first, rest)) = contour.split_first() {
                            path.move_to(first.x, first.y);
                            for p in rest { path.line_to(p.x, p.y); }
                            if contour.len() > 2 && contour.last() == Some(first) { path.close(); }
                        }
                    }
                    if let Some(path) = path.finish() {
                        canvas.fill(&path, *fill, outline.hatch, self.hatch_spacing.get());
                        if *alpha > 0 && *width > 0.0 {
                            let mut style = Stroke { width: *width, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Default::default() };
                            let pattern: &[f32] = match outline.pen {
                                2 => &[3.0, 2.0], 3 => &[1.0, 2.0], 4 => &[4.0, 2.0, 1.0, 2.0],
                                5 => &[4.0, 2.0, 1.0, 2.0, 1.0, 2.0], _ => &[],
                            };
                            if !pattern.is_empty() {
                                let unit = width.max(3.0);
                                style.dash = tiny_skia::StrokeDash::new(pattern.iter().map(|n| n * unit).collect(), 0.0);
                            }
                            canvas.pixmap.stroke_path(&path, &paint([*r,*g,*b], *alpha), &style, canvas.transform(), None);
                        }
                    }
                }
                Item::Text { position, text, color, size, style } => {
                    if let Some(style) = style {
                        self.styled_text(canvas, *position, text, *color, *size, Some(style));
                    } else {
                        self.text(canvas, *position, text, *color, *size);
                    }
                }
                Item::Raster { start, end, image, placement } => {
                    if let Some(pixmap) = self.raster(image) {
                        if let Some(placement) = placement {
                            canvas.placed_image(&pixmap, placement);
                        } else {
                            canvas.image(
                                &pixmap, start.x, start.y,
                                (end.x - start.x) / pixmap.width() as f32,
                                (end.y - start.y) / pixmap.height() as f32,
                            );
                        }
                    }
                }
                Item::Panel { start, end, color, activity, appearance } => {
                    let Some(rect) = Rect::from_ltrb(start.x, start.y, end.x, end.y) else { continue };
                    if let Some(activity) = activity {
                        let fill = appearance.as_ref().map_or(*color, |style| style.fill);
                        let ink = appearance.as_ref().map_or([26, 51, 76], |style| style.ink);
                        let border = fill.map(|channel| (f32::from(channel) * 0.78) as u8);
                        self.shape(canvas, Shape::RoundedRectangle, *start, *end, border, 1.0, Some(fill), Hatch::Solid);
                        let label = appearance.as_ref().map_or_else(|| activity.label(), |style| style.label.as_str());
                        if label.is_empty() { continue; }
                        let bold = appearance.as_ref().is_none_or(|style| style.bold);
                        let font = self.typeface("Segoe UI", bold, false);
                        let label_width = |size| font.as_ref().map_or_else(|| self.text_width(label, size), |font| {
                            label.chars().map(|ch| font.metrics(ch, size).advance_width).sum::<f32>()
                        });
                        let size = appearance.as_ref().map_or(22.0, |style| style.size).min(rect.height() * 0.66);
                        let scale = ((rect.width() - 12.0).max(0.0) / label_width(size).max(1.0)).min(1.0);
                        let size = size * scale;
                        if size < 2.0 { continue; }
                        let style = ImportedTextStyle { width: rect.width(), height: rect.height(), family: "Segoe UI".into(),
                            bold, italic: false, underline: false, alignment: TextAlignment::Center,
                            equation: false, spans: Vec::new(), native_layout: None };
                        let at = point(start.x, start.y + (rect.height() - size * 1.28) / 2.0);
                        self.styled_text(canvas, at, label, ink, size, Some(&style));
                    } else {
                        canvas.pixmap.fill_rect(rect, &paint(*color, 255), canvas.transform(), None);
                    }
                }
                Item::Collection { members, .. } => self.items(canvas, members),
                Item::Table { .. } => self.items(canvas, &crate::table::objects(item, self)),
                Item::Rotated { item: child, center, radians } => {
                    if let Some((encoded, placement)) = item.raster_geometry() {
                        if let Some(pixmap) = self.raster(encoded) { canvas.placed_image(&pixmap, &placement); }
                        continue;
                    }
                    let local = View::new(canvas.origin, point(1.0, 1.0), canvas.scale, (1, 1));
                    let (pixmap, offset, size) = self.sprite(child, local);
                    let top = canvas.origin.offset(offset).rotate(*center, *radians);
                    let (sin, cos) = radians.sin_cos();
                    let placement = RasterPlacement {
                        origin: top, across: point(size.x * cos, size.x * sin),
                        down: point(-size.y * sin, size.y * cos), viewport: [top; 2], video_mp4: None,
                    };
                    canvas.placed_image(&pixmap, &placement);
                }
            }
        }
    }

    fn shape(&self, canvas: &mut Canvas, shape: Shape, start: Point, end: Point, ink: [u8; 3], width: f32, fill: Option<[u8; 3]>, hatch: Hatch) {
        if shape.is_closed() {
            if let Some(path) = closed_shape(shape, start, end) {
                if let Some(color) = fill {
                    canvas.fill(&path, [color[0], color[1], color[2], 255], hatch, self.hatch_spacing.get());
                }
                canvas.stroke(Some(path), paint(ink, 255), width);
            }
            return;
        }
        match shape {
            Shape::DashedLine | Shape::DashedArrow => {
                if shape == Shape::DashedArrow { canvas.polyline(&arrow_head(start, end, width), paint(ink, 255), width); }
                for (a, b) in dashed_segments(start, end, width) { canvas.line(a, b, ink, width); }
            }
            Shape::Line => canvas.line(start, end, ink, width),
            Shape::Arrow => canvas.arrow(start, end, ink, width),
            Shape::Zigzag | Shape::Curve => {
                let speed = end - start;
                let distance = start.distance(end);
                let normal = point(-speed.y * 0.21, speed.x * 0.21);
                let at = |travel: f32, bend: f32| start.offset(point(
                    speed.x * travel + normal.x * bend, speed.y * travel + normal.y * bend,
                ));
                if distance < 1.0 {
                    return;
                }
                if shape == Shape::Zigzag {
                    canvas.polyline(&[start, at(0.25, 1.0), at(0.5, -1.0), at(0.75, 1.0), end], paint(ink, 255), width);
                } else {
                    let control = at(0.5, 2.0);
                    let mut curve = PathBuilder::new();
                    curve.move_to(start.x, start.y);
                    curve.quad_to(control.x, control.y, end.x, end.y);
                    canvas.stroke(curve.finish(), paint(ink, 255), width);
                }
            }
            Shape::Compass => {
                let radius = start.distance(end);
                canvas.stroke(PathBuilder::from_circle(start.x, start.y, radius), paint(ink, 255), width);
                canvas.dot(start, width.max(3.0) * 0.75, paint(ink, 210));
            }
            Shape::Ruler => {
                canvas.line(start, end, ink, width);
                let delta = end - start;
                let distance = start.distance(end);
                if distance < 1.0 {
                    return;
                }
                let direction = point(delta.x / distance, delta.y / distance);
                for i in 0..=(distance / 12.0) as usize {
                    let offset = i as f32 * 12.0;
                    let a = start.offset(point(direction.x * offset, direction.y * offset));
                    let size = if i % 5 == 0 { 14.0 } else { 7.0 };
                    let b = a.offset(point(-direction.y * size, direction.x * size));
                    canvas.line(a, b, ink, 1.3);
                }
            }
            Shape::Protractor => {
                let radius = start.distance(end);
                let at = |angle: f32, r: f32| start.offset(point(angle.to_radians().cos() * r, -angle.to_radians().sin() * r));
                let mut arc = (0..=180).step_by(3).map(|a| at(a as f32, radius)).collect::<Vec<_>>();
                arc.push(at(0.0, radius));
                canvas.polyline(&arc, paint(ink, 255), width);
                for deg in (0..=180).step_by(5) {
                    let length = if deg % 30 == 0 { 12.0 } else { 5.5 };
                    let angle = deg as f32;
                    canvas.line(at(angle, radius), at(angle, (radius - length).max(0.0)), ink, 1.2);
                    if radius >= 90.0 && deg > 0 && deg < 180 && deg % 30 == 0 {
                        let label = at(angle, radius - 19.0).offset(point(-9.0, -6.0));
                        self.text(canvas, label, &deg.to_string(), ink, 12.0);
                    }
                }
            }
            _ => {}
        }
    }

    fn text(&self, canvas: &mut Canvas, position: Point, text: &str, color: [u8; 3], size: f32) {
        self.styled_text(canvas, position, text, color, size, None);
    }

    fn styled_font(&self, style: &ImportedTextStyle) -> Option<Rc<Font>> {
        self.typeface(&style.family, style.bold, style.italic)
    }

    fn typeface(&self, family: &str, bold: bool, italic: bool) -> Option<Rc<Font>> {
            let (filename, fallback) = font_files(family, bold, italic);
            self.text_fonts.borrow_mut().entry(filename).or_insert_with(|| windows_font(filename).or_else(|| windows_font(fallback)).map(Rc::new)).clone()
    }

    pub fn equation_layout(&self, text: &str, size: f32) -> crate::equation::Layout {
        let regular = self.typeface("Times New Roman", false, false);
        let italic = self.typeface("Times New Roman", false, true);
        crate::equation::layout(text, size, |run, size, slanted| {
            let font = if slanted { &italic } else { &regular };
            font.as_ref().map_or_else(
                || self.text_width(run, size),
                |font| run.chars().map(|ch| font.metrics(ch, size).advance_width).sum(),
            )
        })
    }

    pub fn text_sample(&self, item: &Item) -> Pixmap {
        let (min, max) = item.bounds(|text, size| self.text_width(text, size));
        let extent = max - min;
        let scale = (440.0 / extent.x.max(1.0)).min(150.0 / extent.y.max(1.0)).min(3.0);
        let width = (extent.x * scale + 16.0).ceil() as u32;
        let height = (extent.y * scale + 16.0).ceil() as u32;
        let view = View::new(min - point(8.0 / scale, 8.0 / scale), extent, scale, (width, height));
        self.layer(std::slice::from_ref(item), view)
    }

    fn styled_text(&self, canvas: &mut Canvas, position: Point, text: &str, color: [u8; 3], size: f32,
                   style: Option<&ImportedTextStyle>) {
        if style.is_some_and(|style| style.equation) {
            let layout = self.equation_layout(text, size);
            for glyph in layout.glyphs {
                let style = ImportedTextStyle {
                    width: 10_000.0, height: glyph.size, family: "Times New Roman".into(),
                    bold: false, italic: glyph.italic, underline: false, alignment: TextAlignment::Left,
                    equation: false, spans: Vec::new(), native_layout: None,
                };
                self.styled_text(canvas, position.offset(glyph.at), &glyph.text, color, glyph.size, Some(&style));
            }
            for [start, end] in layout.rules {
                canvas.line(position.offset(start), position.offset(end), color, (size * 0.048).max(1.0));
            }
            return;
        }
        if let Some(style) = style && let Some(native) = style.native_for(text, color) {
            let sx = native.x_units_per_width * style.width;
            let sy = native.y_units_per_size * size;
            for run in &native.runs {
                let font_size = (run.points * (96.0 / 72.0) * sy).clamp(1.0, 200.0);
                let mut run_style = ImportedTextStyle {
                    width: 10_000.0, height: font_size, bold: run.bold, family: run.family.clone(),
                    italic: run.italic, underline: run.underline, alignment: TextAlignment::Left, equation: false, spans: Vec::new(), native_layout: None,
                };
                if run_style.family.is_empty() { run_style.family.clone_from(&style.family); }
                let font = self.styled_font(&run_style);
                let ascent = font.as_deref().or(self.font.as_deref()).and_then(|f| f.horizontal_line_metrics(font_size))
                    .map_or(font_size, |m| m.ascent);
                let at = position.offset(point((run.baseline.x - native.rect[0]) * sx,
                    (run.baseline.y - native.rect[1]) * sy - ascent));
                self.styled_text(canvas, at, &run.text, run.color, font_size, Some(&run_style));
            }
            return;
        }
        let Some(text_layout) = self.layout_text(text, size, color, style, canvas.scale) else { return };
        let layout = &text_layout.layout;
        let width = canvas.pixmap.width() as i32;
        let height = canvas.pixmap.height() as i32;
        let offset_x = ((position.x - canvas.origin.x) * canvas.scale).round() as i32;
        let offset_y = ((position.y - canvas.origin.y) * canvas.scale).round() as i32;
        let pixels = canvas.pixmap.pixels_mut();
        for glyph in layout.glyphs() {
            let (_, bitmap) = text_layout.fonts[glyph.font_index].rasterize_config(glyph.key);
            let color = glyph.user_data.color;
            let start_x = offset_x + glyph.x as i32;
            let start_y = offset_y + glyph.y as i32;
            for (row, glyph_row) in bitmap.chunks(glyph.width.max(1)).enumerate() {
                let y = start_y + row as i32;
                if !(0..height).contains(&y) {
                    continue;
                }
                for (column, alpha) in glyph_row.iter().copied().enumerate() {
                    let x = start_x + column as i32;
                    if alpha == 0 || !(0..width).contains(&x) {
                        continue;
                    }
                    let dest = &mut pixels[(y * width + x) as usize];
                    let blend = |src: u8, dst: u8| {
                        ((u16::from(src) * u16::from(alpha) + u16::from(dst) * u16::from(255 - alpha) + 127) / 255) as u8
                    };
                    *dest = PremultipliedColorU8::from_rgba(
                        blend(color[0], dest.red()), blend(color[1], dest.green()), blend(color[2], dest.blue()),
                        blend(255, dest.alpha()),
                    ).expect("couleur prémultipliée");
                }
            }
        }
        for (line, glyphs) in text_layout.lines() {
            let mut start = 0;
            while start < glyphs.len() {
                let glyph = &glyphs[start];
                let end = start + glyphs[start..].iter().take_while(|next| {
                    next.user_data.start == glyph.user_data.start
                }).count();
                if glyph.user_data.underline {
                    let y = position.y + (line.baseline_y + glyph.key.px * 0.09) / canvas.scale;
                    let x1 = text_layout.sides(glyph).0 / canvas.scale;
                    let x2 = text_layout.sides(&glyphs[end - 1]).1 / canvas.scale;
                    canvas.line(point(position.x + x1, y), point(position.x + x2, y),
                        glyph.user_data.color, (glyph.key.px / canvas.scale * 0.05).max(0.8));
                }
                start = end;
            }
        }
    }

    pub fn text_ascent(&self, size: f32, style: &ImportedTextStyle) -> f32 {
        self.styled_font(style).as_deref().or(self.font.as_deref())
            .and_then(|font| font.horizontal_line_metrics(size)).map_or(size, |metrics| metrics.ascent)
    }

    pub fn text_ink_bounds(&self, text: &str, size: f32, style: &ImportedTextStyle) -> Option<[f32; 4]> {
        self.layout_text(text, size, [0; 3], Some(style), 1.0)?.layout.glyphs().iter()
            .filter(|glyph| glyph.width != 0 && glyph.height != 0)
            .map(|glyph| [glyph.x, glyph.y, glyph.x + glyph.width as f32, glyph.y + glyph.height as f32])
            .reduce(|a, b| [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])])
    }

    pub fn native_runs(&self, text: &str, size: f32, color: [u8; 3], style: &ImportedTextStyle) -> Vec<crate::document::NativeTextRun> {
        let Some(layout) = self.layout_text(text, size, color, Some(style), 1.0) else { return Vec::new(); };
        let mut runs = Vec::new();
        for (line, glyphs) in layout.lines() {
            let mut start = 0;
            while start < glyphs.len() {
                let first = &glyphs[start];
                let end = start + glyphs[start..].iter().take_while(|glyph| glyph.user_data.start == first.user_data.start).count();
                let text: String = glyphs[start..end].iter().map(|glyph| glyph.parent).filter(|ch| !matches!(ch, '\r' | '\n')).collect();
                if !text.is_empty() {
                    let x = layout.sides(first).0;
                    let right = layout.sides(&glyphs[end - 1]).1;
                    let format = style.spans.iter().find(|span| span.start == first.user_data.start && TextLayout::byte(first) < span.end)
                        .map(|span| &span.format);
                    runs.push(crate::document::NativeTextRun {
                        text, baseline: point(x, line.baseline_y), advance: (right - x).max(0.0),
                        points: first.key.px * 0.75,
                        family: format.map_or(style.family.as_str(), |f| f.family.as_ref()).into(),
                        bold: format.map_or(style.bold, |f| f.bold), italic: format.map_or(style.italic, |f| f.italic),
                        underline: first.user_data.underline, color: first.user_data.color,
                    });
                }
                start = end;
            }
        }
        runs
    }

    pub fn positioned_edit(&self, text: &str, size: f32, color: [u8; 3], style: &ImportedTextStyle, view: View) -> Option<PositionedEdit> {
        let native = style.native_for(text, color)?;
        let sx = native.x_units_per_width * style.width;
        let sy = native.y_units_per_size * size;
        let mut words = Vec::with_capacity(native.runs.len());
        let mut offset = 0;
        for run in &native.runs {
            if run.text.is_empty() { continue; }
            let start = offset + text[offset..].find(run.text.as_str())?;
            offset = start + run.text.len();
            let size = (run.points * (96.0 / 72.0) * sy).clamp(1.0, 200.0);
            let format = ImportedTextStyle { width: 10_000.0, height: size, bold: run.bold, family: run.family.clone(),
                italic: run.italic, underline: run.underline, alignment: TextAlignment::Left, equation: false,
                spans: Vec::new(), native_layout: None };
            let origin = point((run.baseline.x - native.rect[0]) * sx,
                (run.baseline.y - native.rect[1]) * sy - self.text_ascent(size, &format));
            let layout = self.edit_layout(&run.text, size, run.color, &format, view)?;
            words.push((start, offset, origin, layout));
        }
        (!words.is_empty()).then_some(PositionedEdit { words })
    }

    pub fn edit_layout(&self, text: &str, size: f32, color: [u8; 3], style: &ImportedTextStyle, view: View) -> Option<TextLayout> {
        self.layout_text(text, size, color, Some(style), view.scale)
    }

    fn layout_text(&self, text: &str, size: f32, color: [u8; 3], style: Option<&ImportedTextStyle>, scale: f32) -> Option<TextLayout> {
        let base = style.and_then(|style| self.styled_font(style)).or_else(|| self.font.clone())?;
        let mut fonts = vec![base];
        let mut layout = Layout::new(CoordinateSystem::PositiveYDown);
        if let Some(style) = style {
            layout.reset(&fontdue::layout::LayoutSettings {
                max_width: Some(style.width * scale),
                horizontal_align: match style.alignment {
                    TextAlignment::Left => HorizontalAlign::Left,
                    TextAlignment::Center => HorizontalAlign::Center,
                    TextAlignment::Right => HorizontalAlign::Right,
                },
                ..Default::default()
            });
        }
        let base_underline = style.is_some_and(|style| style.underline);
        let mut at = 0;
        for span in style.into_iter().flat_map(|style| &style.spans) {
            if span.start < at || span.end <= span.start || !text.is_char_boundary(span.start)
                || !text.is_char_boundary(span.end) { continue; }
            layout.append(&fonts, &TextStyle::with_user_data(&text[at..span.start], size * scale, 0,
                RunInk { start: at, color, underline: base_underline }));
            let format = &span.format;
            let font = self.typeface(&format.family, format.bold, format.italic).unwrap_or_else(|| fonts[0].clone());
            let index = fonts.iter().position(|existing| Rc::ptr_eq(existing, &font)).unwrap_or_else(|| {
                fonts.push(font);
                fonts.len() - 1
            });
            layout.append(&fonts, &TextStyle::with_user_data(&text[span.start..span.end], format.size * scale, index,
                RunInk { start: span.start, color: format.color, underline: format.underline }));
            at = span.end;
        }
        layout.append(&fonts, &TextStyle::with_user_data(&text[at..], size * scale, 0,
            RunInk { start: at, color, underline: base_underline }));
        Some(TextLayout { layout, fonts, scale, size, length: text.len() })
    }

    fn raster(&self, encoded: &Arc<str>) -> Option<Rc<Pixmap>> {
        let key = Arc::as_ptr(encoded) as *const u8 as usize;
        let mut cache = self.raster_cache.borrow_mut();
        if let Some((source, image)) = cache.images.get(&key)
            && Weak::ptr_eq(source, &Arc::downgrade(encoded))
        {
            return Some(image.clone());
        }
        let image = Rc::new(decode_image(&STANDARD.decode(encoded.as_bytes()).ok()?).ok()?);
        if cache.bytes + image.data().len() > 96 * 1024 * 1024 {
            *cache = RasterCache::default();
        }
        cache.bytes += image.data().len();
        cache.images.insert(key, (Arc::downgrade(encoded), image.clone()));
        Some(image)
    }

    pub fn export_backgrounds(&self, directory: &Path) -> Result<(), Box<dyn std::error::Error>> {
        std::fs::create_dir_all(directory)?;
        for background in Background::ALL {
            let path = directory.join(background.filename());
            match background {
                Background::Orbit => std::fs::write(path, ORBIT)?,
                Background::StellarNavigation => std::fs::write(path, STELLAR)?,
                _ => self.paper(background, None, WIDTH).save_png(path)?,
            }
        }
        Ok(())
    }
}

pub(crate) fn closed_shape(shape: Shape, start: Point, end: Point) -> Option<tiny_skia::Path> {
    let rect = Rect::from_ltrb(start.x.min(end.x), start.y.min(end.y), start.x.max(end.x), start.y.max(end.y))?;
    let at = |x: f32, y: f32| point(rect.left() + x * rect.width(), rect.top() + y * rect.height());
    let mut path = PathBuilder::new();
    let points = match shape {
        Shape::Rectangle => return Some(PathBuilder::from_rect(rect)),
        Shape::Ellipse => return PathBuilder::from_oval(rect),
        Shape::RoundedRectangle => {
            let (left, top, right, bottom) = (rect.left(), rect.top(), rect.right(), rect.bottom());
            let radius = (rect.width().min(rect.height()) * 0.2).min(32.0);
            path.move_to(left + radius, top);
            path.line_to(right - radius, top);
            path.quad_to(right, top, right, top + radius);
            path.line_to(right, bottom - radius);
            path.quad_to(right, bottom, right - radius, bottom);
            path.line_to(left + radius, bottom);
            path.quad_to(left, bottom, left, bottom - radius);
            path.line_to(left, top + radius);
            path.quad_to(left, top, left + radius, top);
            path.close();
            return path.finish();
        }
        Shape::Triangle => vec![start, point(start.x, end.y), end],
        Shape::IsoscelesTriangle => vec![at(0.5, 0.0), at(1.0, 1.0), at(0.0, 1.0)],
        Shape::Diamond => vec![at(0.5, 0.0), at(1.0, 0.5), at(0.5, 1.0), at(0.0, 0.5)],
        Shape::BlockArrow => vec![at(0.0, 0.28), at(0.58, 0.28), at(0.58, 0.0), at(1.0, 0.5),
            at(0.58, 1.0), at(0.58, 0.72), at(0.0, 0.72)],
        Shape::Pentagon | Shape::Hexagon | Shape::Star => {
            let sides = match shape { Shape::Pentagon => 5, Shape::Hexagon => 6, _ => 10 };
            (0..sides).map(|index| {
                let angle = std::f32::consts::TAU * index as f32 / sides as f32 - std::f32::consts::FRAC_PI_2;
                let radius = if shape == Shape::Star && index % 2 == 1 { 0.21 } else { 0.5 };
                at(0.5 + radius * angle.cos(), 0.5 + radius * angle.sin())
            }).collect()
        }
        _ => return None,
    };
    path.move_to(points[0].x, points[0].y);
    for p in &points[1..] {
        path.line_to(p.x, p.y);
    }
    path.close();
    path.finish()
}

pub fn arrow_head(a: Point, b: Point, width: f32) -> [Point; 3] {
    let delta = b - a;
    let angle = delta.y.atan2(delta.x);
    let size = (width * 3.5 + 9.0).min(a.distance(b) * 0.5);
    let tip = |direction: f32| b.offset(point(-size * direction.cos(), -size * direction.sin()));
    [tip(angle - 0.48), b, tip(angle + 0.48)]
}

pub fn dashed_segments(start: Point, end: Point, width: f32) -> impl Iterator<Item = (Point, Point)> {
    let length = start.distance(end);
    let period = (width * 5.0).max(15.0);
    let dash = period * 0.6;
    let at = move |distance: f32| {
        let t = distance / length;
        point(start.x + (end.x - start.x) * t, start.y + (end.y - start.y) * t)
    };
    (0..(length / period).ceil() as usize).map(move |i| {
        let offset = i as f32 * period;
        (at(offset), at((offset + dash).min(length)))
    })
}

pub fn shape_outline(shape: Shape, start: Point, end: Point) -> Option<Vec<Point>> {
    use tiny_skia::PathSegment::*;
    if shape == Shape::Line {
        return Some(vec![start, end]);
    }
    let path = closed_shape(shape, start, end)?;
    let mut outline = Vec::new();
    let from = |p: tiny_skia::Point| point(p.x, p.y);
    for segment in path.segments() {
        match segment {
            MoveTo(p) | LineTo(p) => outline.push(from(p)),
            QuadTo(p1, p2) => {
                let p0 = *outline.last()?;
                let (p1, p2) = (from(p1), from(p2));
                for step in 1..=16 {
                    let t = step as f32 / 16.0;
                    let u = 1.0 - t;
                    let scalar = |a, b, c| a * u * u + 2.0 * b * u * t + c * t * t;
                    outline.push(point(scalar(p0.x, p1.x, p2.x), scalar(p0.y, p1.y, p2.y)));
                }
            }
            CubicTo(p1, p2, p3) => {
                let p0 = *outline.last()?;
                let (p1, p2, p3) = (from(p1), from(p2), from(p3));
                for step in 1..=24 {
                    let t = step as f32 / 24.0;
                    let u = 1.0 - t;
                    let scalar = |a, b, c, d| a * u * u * u + 3.0 * b * u * u * t + 3.0 * c * u * t * t + d * t * t * t;
                    outline.push(point(scalar(p0.x, p1.x, p2.x, p3.x), scalar(p0.y, p1.y, p2.y, p3.y)));
                }
            }
            Close => {
                let first = *outline.first()?;
                if outline.last() != Some(&first) { outline.push(first); }
            }
        }
    }
    Some(outline)
}

pub(crate) fn font_files(family: &str, bold: bool, italic: bool) -> (&'static str, &'static str) {
    let variants = match family.to_ascii_lowercase().as_str() {
        "arial" | "helvetica" => ["arial.ttf", "arialbd.ttf", "ariali.ttf", "arialbi.ttf"],
        "noto sans" => ["NotoSans-Regular.ttf", "NotoSans-Bold.ttf", "NotoSans-Italic.ttf", "NotoSans-BoldItalic.ttf"],
        "times new roman" => ["times.ttf", "timesbd.ttf", "timesi.ttf", "timesbi.ttf"],
        "aptos" => ["Aptos.ttf", "Aptos-Bold.ttf", "Aptos-Italic.ttf", "Aptos-BoldItalic.ttf"],
        "georgia" => ["georgia.ttf", "georgiab.ttf", "georgiai.ttf", "georgiaz.ttf"],
        "verdana" => ["verdana.ttf", "verdanab.ttf", "verdanai.ttf", "verdanaz.ttf"],
        "consolas" => ["consola.ttf", "consolab.ttf", "consolai.ttf", "consolaz.ttf"],
        "comic sans ms" => ["comic.ttf", "comicbd.ttf", "comici.ttf", "comicz.ttf"],
        "segoe ui" => ["segoeui.ttf", "segoeuib.ttf", "segoeuii.ttf", "segoeuiz.ttf"],
        _ => ["calibri.ttf", "calibrib.ttf", "calibrii.ttf", "calibriz.ttf"],
    };
    let weight = usize::from(bold) + 2 * usize::from(italic);
    let filename = variants[weight];
    let fallback = ["segoeui.ttf", "segoeuib.ttf", "segoeuii.ttf", "segoeuiz.ttf"][weight];
    (filename, fallback)
}

pub(crate) fn font_bytes(name: &str) -> Option<Vec<u8>> {
    let system = std::env::var_os("WINDIR").map(|dir| std::path::PathBuf::from(dir).join("Fonts"));
    let user = std::env::var_os("LOCALAPPDATA").map(|dir| std::path::PathBuf::from(dir).join("Microsoft/Windows/Fonts"));
    [system, user].into_iter().flatten().find_map(|dir| std::fs::read(dir.join(name)).ok())
}

fn windows_font(name: &str) -> Option<Font> {
    Font::from_bytes(font_bytes(name)?, FontSettings::default()).ok()
}

pub fn decode_image(bytes: &[u8]) -> image::ImageResult<Pixmap> {
    let mut reader = image::ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8_192);
    limits.max_image_height = Some(8_192);
    limits.max_alloc = Some(128 * 1024 * 1024);
    reader.limits(limits);
    let image = reader.decode()?.to_rgba8();
    let width = image.width();
    let height = image.height();
    let mut pixmap = Pixmap::new(width, height)
        .ok_or_else(|| std::io::Error::other("dimensions de l’image invalides"))?;
    for (out, pixel) in pixmap.pixels_mut().iter_mut().zip(image.pixels()) {
        *out = tiny_skia::ColorU8::from_rgba(pixel[0], pixel[1], pixel[2], pixel[3]).premultiply();
    }
    Ok(pixmap)
}

fn system_font() -> Option<Font> {
    let windows = std::env::var_os("WINDIR").map(std::path::PathBuf::from);
    let paths = [
        windows.map(|path| path.join("Fonts").join("segoeui.ttf")),
        Some("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf".into()),
        Some("/usr/share/fonts/dejavu-sans-fonts/DejaVuSans.ttf".into()),
        Some("/System/Library/Fonts/Supplemental/Arial.ttf".into()),
    ];
    paths.into_iter().flatten().find_map(|path| {
        let data = std::fs::read(path).ok()?;
        Font::from_bytes(data, FontSettings::default()).ok()
    })
}

pub(crate) enum PaperMark {
    Line(Point, Point, [u8; 3], f32),
    Dot(Point, f32, [u8; 3]),
    Label(Point, String, [u8; 3], f32),
}

fn paper_grid(mark: &mut impl FnMut(PaperMark), spacing: usize, light: [u8; 3], dark: [u8; 3]) {
    for (i, x) in (0..WIDTH).step_by(spacing).enumerate() {
        paper_vertical(mark, x as f32, if i % 5 == 0 { dark } else { light }, 1.25);
    }
    for (i, y) in (0..HEIGHT).step_by(spacing).enumerate() {
        paper_horizontal(mark, y as f32, if i % 5 == 0 { dark } else { light }, 1.25);
    }
}

fn paper_horizontal(mark: &mut impl FnMut(PaperMark), y: f32, color: [u8; 3], width: f32) {
    paper_line(mark, point(0.0, y), point(WIDTH as f32, y), color, width);
}

fn paper_vertical(mark: &mut impl FnMut(PaperMark), x: f32, color: [u8; 3], width: f32) {
    paper_line(mark, point(x, 0.0), point(x, HEIGHT as f32), color, width);
}

fn paper_line(mark: &mut impl FnMut(PaperMark), a: Point, b: Point, color: [u8; 3], width: f32) {
    mark(PaperMark::Line(a, b, color, width));
}

fn paper_arrow(mark: &mut impl FnMut(PaperMark), a: Point, b: Point, color: [u8; 3], width: f32) {
    paper_line(mark, a, b, color, width);
    let [a, tip, b] = arrow_head(a, b, width);
    paper_line(mark, a, tip, color, width);
    paper_line(mark, tip, b, color, width);
}

fn paper_axes(mark: &mut impl FnMut(PaperMark)) {
    let origin = point(720.0, 405.0);
    for i in -17..=17 {
        let x = origin.x + i as f32 * 40.0;
        paper_vertical(mark, x, LIGHT_GUIDE, 1.0);
        if i != 0 {
            paper_line(mark, point(x, origin.y - 5.0), point(x, origin.y + 5.0), GRAPHITE, 1.6);
            if i % 2 == 0 {
                mark(PaperMark::Label(point(x - 7.0, origin.y + 8.0), i.to_string(), GRAPHITE, 13.0));
            }
        }
    }
    for i in -9..=9 {
        let y = origin.y - i as f32 * 40.0;
        paper_horizontal(mark, y, LIGHT_GUIDE, 1.0);
        if i != 0 {
            paper_line(mark, point(origin.x - 5.0, y), point(origin.x + 5.0, y), GRAPHITE, 1.6);
            if i % 2 == 0 {
                mark(PaperMark::Label(point(origin.x - 25.0, y - 10.0), i.to_string(), GRAPHITE, 13.0));
            }
        }
    }
    paper_arrow(mark, point(22.0, origin.y), point(1417.0, origin.y), GRAPHITE, 2.2);
    paper_arrow(mark, point(origin.x, 789.0), point(origin.x, 20.0), GRAPHITE, 2.2);
    mark(PaperMark::Label(point(origin.x - 15.0, origin.y + 6.0), "0".to_owned(), GRAPHITE, 13.0));
    mark(PaperMark::Label(point(1403.0, origin.y - 25.0), "x".to_owned(), GRAPHITE, 17.0));
    mark(PaperMark::Label(point(origin.x + 11.0, 21.0), "y".to_owned(), GRAPHITE, 17.0));
}


pub(crate) fn smooth_path(points: &[Point]) -> Option<tiny_skia::Path> {
    let tangent = |before: f32, after: f32| {
        if before * after > 0.0 { 2.0 * before * after / (before + after) } else { 0.0 }
    };
    let mut path = PathBuilder::new();
    path.move_to(points[0].x, points[0].y);
    for i in 0..points.len() - 1 {
        let a = points[i];
        let b = points[i + 1];
        let delta = b - a;
        let before = if i == 0 { delta } else { a - points[i - 1] };
        let after = points.get(i + 2).map_or(delta, |p| *p - b);
        path.cubic_to(
            a.x + tangent(before.x, delta.x) / 3.0, a.y + tangent(before.y, delta.y) / 3.0,
            b.x - tangent(delta.x, after.x) / 3.0, b.y - tangent(delta.y, after.y) / 3.0, b.x, b.y,
        );
    }
    path.finish()
}

struct Canvas {
    pixmap: Pixmap,
    scale: f32,
    origin: Point,
}

impl Canvas {
    fn new(view: View) -> Self {
        Self {
            pixmap: Pixmap::new(view.pixels.0, view.pixels.1).expect("dimensions du tableau"),
            scale: view.scale,
            origin: view.origin,
        }
    }

    fn transform(&self) -> Transform {
        Transform::from_row(self.scale, 0.0, 0.0, self.scale, -self.origin.x * self.scale, -self.origin.y * self.scale)
    }

    fn image(&mut self, pixmap: &Pixmap, x: f32, y: f32, sx: f32, sy: f32) {
        let transform = Transform::from_row(sx * self.scale, 0.0, 0.0, sy * self.scale,
            (x - self.origin.x) * self.scale, (y - self.origin.y) * self.scale);
        let paint = PixmapPaint { quality: FilterQuality::Bicubic, ..PixmapPaint::default() };
        self.pixmap.draw_pixmap(0, 0, pixmap.as_ref(), &paint, transform, None);
    }

    fn placed_image(&mut self, pixmap: &Pixmap, placement: &RasterPlacement) {
        let sx = self.scale / pixmap.width() as f32;
        let sy = self.scale / pixmap.height() as f32;
        let transform = Transform::from_row(
            placement.across.x * sx, placement.across.y * sx,
            placement.down.x * sy, placement.down.y * sy,
            (placement.origin.x - self.origin.x) * self.scale,
            (placement.origin.y - self.origin.y) * self.scale,
        );
        let paint = PixmapPaint { quality: FilterQuality::Bicubic, ..PixmapPaint::default() };
        self.pixmap.draw_pixmap(0, 0, pixmap.as_ref(), &paint, transform, None);
    }

    fn line(&mut self, a: Point, b: Point, color: [u8; 3], width: f32) {
        self.polyline(&[a, b], paint(color, 255), width);
    }

    fn arrow(&mut self, a: Point, b: Point, color: [u8; 3], width: f32) {
        self.line(a, b, color, width);
        self.polyline(&arrow_head(a, b, width), paint(color, 255), width);
    }

    fn fill(&mut self, path: &tiny_skia::Path, [r,g,b,alpha]: [u8; 4], hatch: Hatch, spacing: usize) {
        if alpha == 0 { return; }
        let transform = self.transform();
        let tile;
        let mut brush = paint([r,g,b], alpha);
        if hatch != Hatch::Solid {
            let mut pattern = Pixmap::new(spacing as u32, spacing as u32).unwrap();
            let color = Color::from_rgba8(r,g,b,alpha).premultiply().to_color_u8();
            for (i,pixel) in pattern.pixels_mut().iter_mut().enumerate() {
                let (x,y) = (i % spacing, i / spacing);
                if (x + y) % spacing <= 1 || (hatch == Hatch::Crossed && (x + spacing - y) % spacing <= 1) { *pixel = color; }
            }
            tile = pattern;
            brush.shader = tiny_skia::Pattern::new(tile.as_ref(), tiny_skia::SpreadMode::Repeat,
                FilterQuality::Bilinear, 1.0, Transform::identity());
        }
        self.pixmap.fill_path(path, &brush, tiny_skia::FillRule::EvenOdd, transform, None);
    }

    fn dot(&mut self, p: Point, radius: f32, ink: Paint<'_>) {
        if let Some(path) = PathBuilder::from_circle(p.x, p.y, radius) {
            self.pixmap.fill_path(&path, &ink, tiny_skia::FillRule::Winding, self.transform(), None);
        }
    }

    fn polyline(&mut self, points: &[Point], ink: Paint<'_>, width: f32) {
        if let Some(first) = points.first() {
            let mut path = PathBuilder::new();
            path.move_to(first.x, first.y);
            for point in &points[1..] {
                path.line_to(point.x, point.y);
            }
            self.stroke(path.finish(), ink, width);
        }
    }

    fn smooth_stroke(&mut self, points: &[Point], ink: Paint<'_>, width: f32) {
        self.stroke(smooth_path(points), ink, width);
    }

    fn stroke(&mut self, path: Option<tiny_skia::Path>, ink: Paint<'_>, width: f32) {
        if let Some(path) = path {
            let style = Stroke { width, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Stroke::default() };
            self.pixmap.stroke_path(&path, &ink, &style, self.transform(), None);
        }
    }
}

fn point(x: f32, y: f32) -> Point {
    Point { x, y }
}

pub fn turn_wheel(art: &Pixmap, angle: f32) -> Pixmap {
    let center = art.width() as f32 * 0.5;
    let mut turned = Pixmap::new(art.width(), art.height()).expect("roue carrée");
    let transform = Transform::from_rotate_at(angle.to_degrees(), center, center);
    turned.draw_pixmap(0, 0, art.as_ref(), &PixmapPaint { quality: FilterQuality::Bilinear, ..Default::default() }, transform, None);
    turned
}

pub fn rotate_sprite(image: &Pixmap, origin: Point, size: Point, pivot: Point, angle: f32) -> (Pixmap, Point, Point) {
    rotate_at_resolution(image, origin, size, pivot, angle, 4096.0)
}

pub fn rotate_preview(image: &Pixmap, origin: Point, size: Point, pivot: Point, angle: f32) -> (Pixmap, Point, Point) {
    // Limit transient resampling independently of display DPI and the final board render.
    rotate_at_resolution(image, origin, size, pivot, angle, 800.0)
}

fn rotate_at_resolution(image: &Pixmap, origin: Point, size: Point, pivot: Point, angle: f32, limit: f32) -> (Pixmap, Point, Point) {
    let [min, max] = rotate_bounds([origin, origin.offset(size)], pivot, angle);
    let extent = max - min;
    let scale = (image.width() as f32 / size.x).min(limit / extent.x.max(extent.y));
    let width = (extent.x * scale).ceil().max(1.0) as u32;
    let height = (extent.y * scale).ceil().max(1.0) as u32;
    let mut result = Pixmap::new(width, height).unwrap();
    let (sin, cos) = angle.sin_cos();
    let sx = scale * size.x / image.width() as f32;
    let sy = scale * size.y / image.height() as f32;
    let offset = origin.rotate(pivot, angle) - min;
    let transform = Transform::from_row(cos * sx, sin * sx, -sin * sy, cos * sy, offset.x * scale, offset.y * scale);
    result.draw_pixmap(0, 0, image.as_ref(), &PixmapPaint {
        quality: FilterQuality::Bilinear, ..PixmapPaint::default()
    }, transform, None);
    (result, min, point(width as f32 / scale, height as f32 / scale))
}

fn paint([r, g, b]: [u8; 3], alpha: u8) -> Paint<'static> {
    let mut paint = Paint { anti_alias: true, ..Paint::default() };
    paint.set_color_rgba8(r, g, b, alpha);
    paint
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wheel_fits_long_names_in_a_class_size_sector() {
        let renderer = Renderer::new();
        let name = "Alexandre-Maximilien Dupré";
        let (shown, size, offset) = renderer.wheel_label(name, 29, 353.0);
        let half = renderer.text_width(&shown, size) * 0.5;
        assert_eq!(shown, name);
        assert!(offset + half <= 353.0 * 0.88);
        assert!(size >= 12.0);
    }

    #[test]
    fn export_composites_a_translucent_stroke_over_white() {
        let renderer = Renderer::new();
        let mut page = Page::new(Background::White);
        page.items_mut().push(Item::Stroke {
            points: vec![point(120.0, 100.0), point(220.0, 100.0)],
            color: [0, 80, 255],
            width: 16.0,
            marker: true,
        });
        let overlay = renderer.layer(&page.items, View::standard(WIDTH));
        let exported = renderer.composite(&page, WIDTH);

        assert_eq!(overlay.pixel(180, 100).unwrap().alpha(), 82);
        let ink = exported.pixel(180, 100).unwrap();
        assert_eq!(ink.alpha(), 255);
        assert_eq!(ink.red(), 173);
        assert_eq!(exported.pixel(0, 0).unwrap().red(), 255);
        assert_eq!(exported.height(), HEIGHT);
    }

    #[test]
    fn flipchart_picture_is_visible_and_selectable_beyond_its_source_page() {
        let renderer = Renderer::new();
        let mut sample = Pixmap::new(240, 150).unwrap();
        sample.fill(Color::from_rgba8(196, 24, 31, 255));
        let mut picture = Item::Raster {
            start: point(80.0, -40.0),
            end: point(320.0, 110.0),
            image: STANDARD.encode(sample.encode_png().unwrap()).into(),
            placement: Some(RasterPlacement {
                origin: point(80.0, -40.0),
                across: point(240.0, 0.0),
                down: point(0.0, 150.0),
                viewport: [point(180.0, 0.0), point(1260.0, 810.0)], video_mp4: None,
            }),
        };
        assert!(picture.hit(point(100.0, -20.0), |_, _| unreachable!()));
        picture.translate(point(-10.0, -20.0));
        let mut page = Page::new(Background::White);
        page.items_mut().push(picture);
        let view = renderer.fit_page(&page, point(1200.0, 870.0), 1.0, true);
        let image = renderer.layer(&page.items, view);
        assert_eq!(view.origin, point(70.0, -60.0));
        assert_eq!(image.pixel(20, 20).unwrap().red(), 196);
        let (sprite, _, _) = renderer.sprite(&page.items[0], view);
        assert_eq!(sprite.pixel(38, 38).unwrap().red(), 196);
    }
}
