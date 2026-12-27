use serde::{Deserialize, Serialize};
use std::sync::Arc;

pub const WIDTH: u32 = 1440;
pub const HEIGHT: u32 = 810;

#[derive(Clone, Copy, Default, Debug, Serialize, Deserialize, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

impl Point {
    pub fn distance(self, other: Self) -> f32 {
        (self.x - other.x).hypot(self.y - other.y)
    }

    pub fn offset(self, delta: Self) -> Self {
        Self { x: self.x + delta.x, y: self.y + delta.y }
    }

    pub fn rotate(self, center: Self, radians: f32) -> Self {
        let delta = self - center;
        let (sin, cos) = radians.sin_cos();
        center.offset(Self { x: delta.x * cos - delta.y * sin, y: delta.x * sin + delta.y * cos })
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Background {
    Orbit,
    StellarNavigation,
    White,
    Dots,
    Grid,
    Lines,
    Seyes,
    Axes,
    Isometric,
    Millimeter,
    Music,
}

impl Background {
    pub const ALL: [Self; 11] = [
        Self::Orbit, Self::White, Self::Dots, Self::Grid, Self::Lines,
        Self::Seyes, Self::Axes, Self::Isometric, Self::Millimeter, Self::Music, Self::StellarNavigation,
    ];

    pub const PAPERS: [Self; 9] = [
        Self::White, Self::Dots, Self::Grid, Self::Lines, Self::Seyes,
        Self::Axes, Self::Isometric, Self::Millimeter, Self::Music,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Orbit => "Orbite",
            Self::StellarNavigation => "Navigation stellaire",
            Self::White => "Blanc",
            Self::Dots => "Pointillé",
            Self::Grid => "Quadrillé",
            Self::Lines => "Ligné",
            Self::Seyes => "Séyès",
            Self::Axes => "Repère",
            Self::Isometric => "Isométrique",
            Self::Millimeter => "Millimétré",
            Self::Music => "Portées",
        }
    }

    pub fn filename(self) -> &'static str {
        match self {
            Self::Orbit => "orbite.png",
            Self::StellarNavigation => "navigation-stellaire.png",
            Self::White => "blanc.png",
            Self::Dots => "pointille.png",
            Self::Grid => "quadrille.png",
            Self::Lines => "ligne.png",
            Self::Seyes => "seyes.png",
            Self::Axes => "repere.png",
            Self::Isometric => "isometrique.png",
            Self::Millimeter => "millimetre.png",
            Self::Music => "portees.png",
        }
    }
}

pub const COLORS: [[u8; 3]; 8] = [
    [35, 40, 37], [195, 53, 45], [26, 113, 90], [36, 91, 157],
    [113, 66, 142], [224, 153, 44], [211, 82, 122], [110, 117, 110],
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Select, Pen, Marker, Eraser, Text, Line, Arrow, Rectangle, Ellipse, Triangle, Ruler,
    Compass, Protractor,
    Zigzag, Curve, RoundedRectangle, Diamond, Pentagon, Hexagon, Star, BlockArrow, IsoscelesTriangle, DashedLine, DashedArrow, Horizontal, Vertical, Table,
}

impl Tool {
    pub const ALL: [Self; 27] = [
        Self::Select, Self::Pen, Self::Marker, Self::Eraser, Self::Text, Self::Line, Self::Arrow,
        Self::Rectangle, Self::Ellipse, Self::Triangle, Self::Ruler, Self::Compass, Self::Protractor,
        Self::Zigzag, Self::Curve, Self::RoundedRectangle, Self::Diamond, Self::Pentagon,
        Self::Hexagon, Self::Star, Self::BlockArrow, Self::IsoscelesTriangle, Self::DashedLine, Self::DashedArrow, Self::Horizontal, Self::Vertical, Self::Table,
    ];

}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "kebab-case")]
pub enum Shape {
    Line, Arrow, Rectangle, Ellipse, Triangle, Ruler, Compass, Protractor,
    Zigzag, Curve, RoundedRectangle, Diamond, Pentagon, Hexagon, Star, BlockArrow, IsoscelesTriangle, DashedLine, DashedArrow,
}

impl Shape {
    pub fn from_tool(tool: Tool) -> Option<Self> {
        Some(match tool {
            Tool::DashedArrow => Self::DashedArrow, Tool::DashedLine => Self::DashedLine, Tool::Line | Tool::Horizontal | Tool::Vertical => Self::Line, Tool::Arrow => Self::Arrow,
            Tool::Rectangle => Self::Rectangle, Tool::Ellipse => Self::Ellipse,
            Tool::Triangle => Self::Triangle, Tool::Ruler => Self::Ruler,
            Tool::Compass => Self::Compass, Tool::Protractor => Self::Protractor,
            Tool::Zigzag => Self::Zigzag, Tool::Curve => Self::Curve,
            Tool::RoundedRectangle => Self::RoundedRectangle, Tool::Diamond => Self::Diamond,
            Tool::Pentagon => Self::Pentagon, Tool::Hexagon => Self::Hexagon, Tool::Star => Self::Star,
            Tool::BlockArrow => Self::BlockArrow, Tool::IsoscelesTriangle => Self::IsoscelesTriangle,
            _ => return None,
        })
    }

    pub fn is_closed(self) -> bool {
        matches!(self, Self::Rectangle | Self::Ellipse | Self::Triangle | Self::RoundedRectangle
            | Self::Diamond | Self::Pentagon | Self::Hexagon | Self::Star | Self::BlockArrow | Self::IsoscelesTriangle)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Hatch { #[default] Solid, Diagonal, Crossed }

impl Hatch {
    pub fn from_brush(brush: u32) -> Self {
        match brush { 12 => Self::Diagonal, 14 => Self::Crossed, _ => Self::Solid }
    }
    pub fn brush(self) -> u32 {
        match self { Self::Solid => 1, Self::Diagonal => 12, Self::Crossed => 14 }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VectorStyle {
    pub breaks: Vec<usize>,
    pub pen: u32,
    pub hatch: Hatch,
}

impl Default for VectorStyle {
    fn default() -> Self {
        Self { breaks: Vec::new(), pen: 1, hatch: Hatch::Solid }
    }
}

impl VectorStyle {
    pub fn contours<'a>(&'a self, points: &'a [Point]) -> impl Iterator<Item = &'a [Point]> {
        self.breaks.iter().copied().chain(std::iter::once(points.len())).scan(0, move |start, end| {
            let contour = points.get(*start..end)?;
            *start = end;
            Some(contour)
        })
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum Item {
    Stroke { points: Vec<Point>, color: [u8; 3], width: f32, marker: bool },
    Vector {
        points: Vec<Point>, stroke: [u8; 4], width: f32, fill: [u8; 4],
        #[serde(default)] outline: VectorStyle,
    },
    Shape {
        shape: Shape, start: Point, end: Point, color: [u8; 3], width: f32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fill: Option<[u8; 3]>,
        #[serde(default)] hatch: Hatch,
    },
    Text {
        position: Point, text: String, color: [u8; 3], size: f32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        style: Option<ImportedTextStyle>,
    },
    Raster {
        start: Point, end: Point, image: Arc<str>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        placement: Option<RasterPlacement>,
    },
    Table {
        start: Point, end: Point, rows: u8, columns: u8, color: [u8; 3], width: f32,
        #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
        cells: std::collections::BTreeMap<u16, String>,
    },
    Panel { start: Point, end: Point, color: [u8; 3],
        #[serde(default, skip_serializing_if = "Option::is_none")]
        activity: Option<Activity>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        appearance: Option<ActivityAppearance>,
    },
    Rotated { item: Box<Item>, center: Point, radians: f32 },
    Collection { members: Vec<Item>, locked: bool, grouped: bool },
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum Activity {
    Reveal,
    PageLink { target: u64 },
    Card { pair: u32, label: String },
    Container { pair: u32, label: String },
    Media { ext: crate::media::Format, name: String, data: Arc<str> },
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ActivityAppearance {
    pub label: String,
    pub size: f32,
    pub ink: [u8; 3],
    pub fill: [u8; 3],
    pub bold: bool,
}

impl Activity {
    pub fn label(&self) -> &str {
        match self {
            Self::Reveal => "Révéler",
            Self::PageLink { .. } => "Ouvrir la page",
            Self::Card { label, .. } | Self::Container { label, .. } => label,
            Self::Media { name, .. } => name,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ImportedTextStyle {
    pub width: f32,
    pub height: f32,
    pub bold: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub family: String,
    #[serde(default)]
    pub italic: bool,
    #[serde(default)]
    pub underline: bool,
    #[serde(default)]
    pub alignment: TextAlignment,
    #[serde(default)]
    pub equation: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub spans: Vec<crate::text_format::Span>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native_layout: Option<Arc<NativeTextLayout>>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct NativeTextLayout {
    pub source_text: String,
    pub source_color: [u8; 3],
    pub rect: [f32; 4],
    pub x_units_per_width: f32,
    pub y_units_per_size: f32,
    pub runs: Vec<NativeTextRun>,
    pub encoded_runs: Arc<str>,
    pub html: Arc<str>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct NativeTextRun {
    pub text: String,
    pub baseline: Point,
    pub advance: f32,
    pub points: f32,
    pub family: String,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub color: [u8; 3],
}

impl ImportedTextStyle {
    pub fn editable_spans(&self, text: &str, size: f32, color: [u8; 3]) -> std::borrow::Cow<'_, [crate::text_format::Span]> {
        use crate::text_format::{Format, Span};
        let Some(native) = self.native_for(text, color).filter(|_| self.spans.is_empty()) else {
            return std::borrow::Cow::Borrowed(&self.spans);
        };
        let mut spans: Vec<Span> = Vec::new();
        let mut offset = 0;
        for run in &native.runs {
            if run.text.is_empty() { continue; }
            let Some(found) = text[offset..].find(run.text.as_str()) else { continue; };
            let start = offset + found;
            offset = start + run.text.len();
            let font_size = (run.points * (96.0 / 72.0) * native.y_units_per_size * size).clamp(1.0, 200.0);
            let family = if run.family.is_empty() { self.family.as_str() } else { run.family.as_str() };
            if (font_size - size).abs() < 0.01 && run.color == color && family == self.family
                && run.bold == self.bold && run.italic == self.italic && run.underline == self.underline { continue; }
            let format = Format { family: family.into(), size: font_size, color: run.color,
                bold: run.bold, italic: run.italic, underline: run.underline };
            if let Some(last) = spans.last_mut() && last.end == start && last.format == format {
                last.end = offset;
            } else {
                spans.push(Span { start, end: offset, format });
            }
        }
        std::borrow::Cow::Owned(spans)
    }

    pub fn native_for(&self, text: &str, color: [u8; 3]) -> Option<&NativeTextLayout> {
        self.native_layout.as_deref().filter(|layout| layout.source_text == text && layout.source_color == color)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TextAlignment {
    #[default]
    Left,
    Center,
    Right,
}

impl TextAlignment {
    pub fn from_html(value: &str) -> Self {
        match value.trim() {
            "center" => Self::Center,
            "right" | "end" => Self::Right,
            _ => Self::Left,
        }
    }

    pub fn html(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Center => "center",
            Self::Right => "right",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct RasterPlacement {
    pub origin: Point,
    pub across: Point,
    pub down: Point,
    pub viewport: [Point; 2],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub video_mp4: Option<Arc<str>>,
}

impl Item {
    pub fn activity(&self) -> Option<&Activity> {
        match self.unrotated() {
            Self::Panel { activity, .. } => activity.as_ref(),
            Self::Collection { members, grouped: false, .. } => members.first()?.activity(),
            _ => None,
        }
    }

    pub fn raster_geometry(&self) -> Option<(&Arc<str>, RasterPlacement)> {
        match self {
            Self::Raster { start, end, image, placement } => {
                let placement = placement.clone().unwrap_or_else(|| RasterPlacement {
                    origin: *start, across: Point { x: end.x - start.x, y: 0.0 },
                    down: Point { x: 0.0, y: end.y - start.y }, viewport: [*start, *end], video_mp4: None,
                });
                Some((image, placement))
            }
            Self::Rotated { item, center, radians } => {
                let (image, mut placement) = item.raster_geometry()?;
                let zero = Point::default();
                placement.origin = placement.origin.rotate(*center, *radians);
                placement.across = placement.across.rotate(zero, *radians);
                placement.down = placement.down.rotate(zero, *radians);
                Some((image, placement))
            }
            _ => None,
        }
    }

    pub fn straight_segment(&self) -> Option<([Point; 2], f32)> {
        match self {
            Self::Shape { shape: Shape::Line | Shape::DashedLine | Shape::Arrow | Shape::DashedArrow, start, end, width, .. } =>
                Some(([*start, *end], *width)),
            Self::Vector { points, width, outline, .. } if points.len() == 2 && outline.breaks.is_empty() =>
                Some(([points[0], points[1]], *width)),
            Self::Rotated { item, center, radians } => {
                let (ends, width) = item.straight_segment()?;
                Some((ends.map(|point| point.rotate(*center, *radians)), width))
            }
            _ => None,
        }
    }

    pub fn move_segment_endpoint(&mut self, end: bool, target: Point) {
        match self {
            Self::Shape { shape: Shape::Line | Shape::DashedLine | Shape::Arrow | Shape::DashedArrow, start, end: tip, .. } =>
                *if end { tip } else { start } = target,
            Self::Vector { points, outline, .. } if points.len() == 2 && outline.breaks.is_empty() =>
                points[usize::from(end)] = target,
            Self::Rotated { item, center, radians } =>
                item.move_segment_endpoint(end, target.rotate(*center, -*radians)),
            _ => {}
        }
    }

    pub fn unrotated(&self) -> &Self {
        match self { Self::Rotated { item, .. } => item.unrotated(), _ => self }
    }

    pub fn unrotated_mut(&mut self) -> &mut Self {
        match self { Self::Rotated { item, .. } => item.unrotated_mut(), _ => self }
    }

    pub fn rotate_by(&mut self, pivot: Point, angle: f32) {
        let normalize = |angle: f32| angle.rem_euclid(std::f32::consts::TAU);
        match self {
            Self::Rotated { center, radians, item } => {
                let new_center = center.rotate(pivot, angle);
                item.translate(new_center - *center);
                *center = new_center;
                *radians = normalize(*radians + angle);
            }
            _ => *self = Self::Rotated { item: Box::new(self.clone()), center: pivot, radians: normalize(angle) },
        }
    }

    pub fn locked(&self) -> bool {
        matches!(self.unrotated(), Self::Collection { locked: true, .. })
    }

    pub fn is_group(&self) -> bool {
        matches!(self.unrotated(), Self::Collection { grouped: true, .. })
    }

    pub fn set_locked(&mut self, value: bool) {
        if let Self::Collection { locked, grouped, .. } = self.unrotated_mut() {
            *locked = value;
            if *grouped || value { return; }
            let mut members = self.clone().into_members();
            if let Some(item) = members.pop() { *self = item; }
        } else if value {
            *self = Self::Collection { members: vec![self.clone()], locked: true, grouped: false };
        }
    }

    pub fn into_members(self) -> Vec<Self> {
        match self {
            Self::Collection { members, .. } => members,
            Self::Rotated { item, center, radians } if matches!(item.unrotated(), Self::Collection { .. }) => {
                let mut members = item.into_members();
                for child in &mut members { child.rotate_by(center, radians); }
                members
            }
            item => vec![item],
        }
    }

    pub fn flatten_export(&self, out: &mut Vec<Item>) {
        if matches!(self.unrotated(), Self::Collection { .. }) {
            for member in self.clone().into_members() { member.flatten_export(out); }
        } else { out.push(self.clone()); }
    }

    pub fn maintains_aspect_ratio(&self) -> bool {
        matches!(self, Self::Collection { .. } | Self::Rotated { .. } | Self::Text { .. } | Self::Shape { shape: Shape::Compass | Shape::Protractor | Shape::Ruler, .. })
    }

    pub fn resize(&mut self, anchor: Point, scale: Point) {
        let resize = |point: Point| {
            let relative = point - anchor;
            anchor.offset(Point { x: relative.x * scale.x, y: relative.y * scale.y })
        };
        let thickness = (scale.x * scale.y).sqrt();
        match self {
            Self::Stroke { points, width, .. } | Self::Vector { points, width, .. } => {
                points.iter_mut().for_each(|point| *point = resize(*point));
                *width = (*width * thickness).clamp(0.0, 250.0);
            }
            Self::Shape { start, end, width, .. } => {
                *start = resize(*start);
                *end = resize(*end);
                *width = (*width * thickness).clamp(0.1, 250.0);
            }
            Self::Raster { start, end, placement, .. } => {
                *start = resize(*start);
                *end = resize(*end);
                if let Some(placement) = placement {
                    placement.origin = resize(placement.origin);
                    for axis in [&mut placement.across, &mut placement.down] {
                        axis.x *= scale.x;
                        axis.y *= scale.y;
                    }
                }
            }
            Self::Panel { start, end, .. } | Self::Table { start, end, .. } => {
                *start = resize(*start);
                *end = resize(*end);
            }
            Self::Text { position, size, style, .. } => {
                *position = resize(*position);
                *size = (*size * scale.y).clamp(1.0, 200.0);
                if let Some(style) = style {
                    style.width = (style.width * scale.x).clamp(1.0, 10_000.0);
                    style.height = (style.height * scale.y).clamp(1.0, 10_000.0);
                    for span in &mut style.spans {
                        span.format.size = (span.format.size * scale.y).clamp(1.0, 200.0);
                    }
                }
            }
            Self::Collection { members, .. } => members.iter_mut().for_each(|item| item.resize(anchor, scale)),
            Self::Rotated { item, center, .. } => {
                let scale = Point { x: thickness, y: thickness };
                item.resize(anchor, scale);
                let p = *center - anchor;
                *center = anchor.offset(Point { x: p.x * thickness, y: p.y * thickness });
            }
        }
    }

    pub fn push(&mut self, point: Point) {
        match self {
            Self::Stroke { points, .. } => {
                if points.last().is_none_or(|last| last.distance(point) >= 0.6) {
                    points.push(point);
                }
            }
            Self::Shape { end, .. } | Self::Panel { end, .. } => *end = point,
            Self::Text { .. } | Self::Raster { .. } | Self::Rotated { .. } | Self::Vector { .. } | Self::Collection { .. } | Self::Table { .. } => {}
        }
    }

    pub fn translate(&mut self, delta: Point) {
        match self {
            Self::Stroke { points, .. } | Self::Vector { points, .. } => {
                points.iter_mut().for_each(|p| *p = p.offset(delta));
            }
            Self::Shape { start, end, .. } | Self::Panel { start, end, .. } | Self::Table { start, end, .. } => {
                *start = start.offset(delta);
                *end = end.offset(delta);
            }
            Self::Raster { start, end, placement, .. } => {
                *start = start.offset(delta);
                *end = end.offset(delta);
                if let Some(placement) = placement {
                    placement.origin = placement.origin.offset(delta);
                }
            }
            Self::Text { position, .. } => *position = position.offset(delta),
            Self::Collection { members, .. } => members.iter_mut().for_each(|item| item.translate(delta)),
            Self::Rotated { item, center, .. } => {
                item.translate(delta);
                *center = center.offset(delta);
            }
        }
    }

    pub fn hit(&self, point: Point, text_width: impl Fn(&str, f32) -> f32 + Copy) -> bool {
        match self {
            Self::Collection { members, .. } => members.iter().any(|item| item.hit(point, text_width)),
            Self::Table { start, end, .. } => (start.x..=end.x).contains(&point.x) && (start.y..=end.y).contains(&point.y),
            Self::Rotated { item, center, radians } => item.hit(point.rotate(*center, -*radians), text_width),
            Self::Stroke { points, width, .. } => {
                let tolerance = 9.0 + width / 2.0;
                points.iter().any(|p| p.distance(point) <= tolerance)
                    || points.windows(2).any(|p| near_segment(point, p[0], p[1], tolerance))
            }
            Self::Vector { points, width, fill, outline, .. } => {
                if outline.contours(points).flat_map(|part| part.windows(2)).any(|p| near_segment(point, p[0], p[1], 6.0 + width / 2.0)) {
                    return true;
                }
                fill[3] != 0 && outline.contours(points).flat_map(|part| part.iter().zip(part.iter().cycle().skip(1))).fold(false, |inside, (a, b)| {
                    let crosses = (a.y > point.y) != (b.y > point.y);
                    inside ^ (crosses && point.x < (b.x - a.x) * (point.y - a.y) / (b.y - a.y) + a.x)
                })
            }
            Self::Shape { shape: Shape::Line | Shape::DashedLine | Shape::DashedArrow | Shape::Arrow | Shape::Ruler, start, end, width, .. } => {
                near_segment(point, *start, *end, 12.0 + width / 2.0)
            }
            Self::Shape { shape: Shape::Compass, start, end, .. } => {
                point.distance(*start) <= start.distance(*end) + 10.0
            }
            Self::Shape { shape: Shape::Protractor, start, end, .. } => {
                let radius = start.distance(*end);
                point.y <= start.y + 10.0 && point.distance(*start) <= radius + 10.0
            }
            Self::Shape { shape: Shape::Zigzag | Shape::Curve, .. } => {
                let (min, max) = self.bounds(text_width);
                point.x >= min.x - 8.0 && point.x <= max.x + 8.0
                    && point.y >= min.y - 8.0 && point.y <= max.y + 8.0
            }
            Self::Shape { start, end, .. } | Self::Raster { start, end, .. } | Self::Panel { start, end, .. } => {
                point.x >= start.x.min(end.x) - 8.0 && point.x <= start.x.max(end.x) + 8.0
                    && point.y >= start.y.min(end.y) - 8.0 && point.y <= start.y.max(end.y) + 8.0
            }
            Self::Text { position, text, size, style, .. } => {
                let width = style.as_ref().map_or_else(|| text_width(text, *size), |style| style.width);
                let height = style.as_ref().map_or(size * 1.25, |style| style.height);
                point.x >= position.x - 6.0 && point.x <= position.x + width + 6.0
                    && point.y >= position.y - 6.0 && point.y <= position.y + height
            }
        }
    }

    pub fn bounds(&self, text_width: impl Fn(&str, f32) -> f32 + Copy) -> (Point, Point) {
        match self {
            Self::Collection { members, .. } => members.iter().map(|item| item.bounds(text_width)).reduce(|(a,b),(c,d)| (
                Point { x:a.x.min(c.x), y:a.y.min(c.y) }, Point { x:b.x.max(d.x), y:b.y.max(d.y) },
            )).unwrap_or_default(),
            Self::Rotated { item, center, radians } => {
                let (min, max) = item.bounds(text_width);
                let [a, b] = rotate_bounds([min, max], *center, *radians);
                (a, b)
            }
            Self::Stroke { points, .. } | Self::Vector { points, .. } => {
                points.iter().fold(
                    (Point { x: f32::INFINITY, y: f32::INFINITY },
                     Point { x: f32::NEG_INFINITY, y: f32::NEG_INFINITY }),
                    |(min, max), p| (
                        Point { x: min.x.min(p.x), y: min.y.min(p.y) },
                        Point { x: max.x.max(p.x), y: max.y.max(p.y) },
                    ),
                )
            }
            Self::Shape { shape: shape @ (Shape::Compass | Shape::Protractor), start, end, .. } => {
                let radius = start.distance(*end);
                (*start - Point { x: radius, y: radius },
                 start.offset(Point { x: radius, y: if *shape == Shape::Compass { radius } else { 0.0 } }))
            }
            Self::Shape { shape: Shape::Zigzag | Shape::Curve, start, end, .. } => {
                let delta = *end - *start;
                let extra = Point { x: delta.y.abs() * 0.21, y: delta.x.abs() * 0.21 };
                let min = Point { x: start.x.min(end.x), y: start.y.min(end.y) };
                let max = Point { x: start.x.max(end.x), y: start.y.max(end.y) };
                (min - extra, max.offset(extra))
            }
            Self::Shape { start, end, .. } | Self::Raster { start, end, .. } | Self::Panel { start, end, .. } | Self::Table { start, end, .. } => (
                Point { x: start.x.min(end.x), y: start.y.min(end.y) },
                Point { x: start.x.max(end.x), y: start.y.max(end.y) },
            ),
            Self::Text { position, text, size, style, .. } => (
                *position, position.offset(Point {
                    x: style.as_ref().map_or_else(|| text_width(text, *size), |style| style.width),
                    y: style.as_ref().map_or_else(|| size * 1.16 * text.lines().count().max(1) as f32, |style| style.height),
                }),
            ),
        }
    }
}

impl std::ops::Sub for Point {
    type Output = Self;

    fn sub(self, other: Self) -> Self {
        Self { x: self.x - other.x, y: self.y - other.y }
    }
}

pub fn rotate_bounds([min, max]: [Point; 2], center: Point, angle: f32) -> [Point; 2] {
    let corners = [min, Point { x: max.x, y: min.y }, max, Point { x: min.x, y: max.y }]
        .map(|p| p.rotate(center, angle));
    corners.into_iter().skip(1).fold([corners[0]; 2], |[min, max], p| [
        Point { x: min.x.min(p.x), y: min.y.min(p.y) },
        Point { x: max.x.max(p.x), y: max.y.max(p.y) },
    ])
}

pub(crate) fn near_segment(point: Point, a: Point, b: Point, tolerance: f32) -> bool {
    let delta = b - a;
    let relative = point - a;
    let squared_length = delta.x * delta.x + delta.y * delta.y;
    if squared_length <= f32::EPSILON {
        return point.distance(a) <= tolerance;
    }
    let progress = ((relative.x * delta.x + relative.y * delta.y) / squared_length).clamp(0.0, 1.0);
    point.distance(a.offset(Point { x: progress * delta.x, y: progress * delta.y })) <= tolerance
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Page {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<u64>,
    pub background: Background,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<Arc<str>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_extent: Option<[Point; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pdf_page: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pdf_text: Option<Arc<str>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flipchart_origin: Option<u32>,
    pub items: Arc<Vec<Item>>,
}

impl Page {
    pub fn items_mut(&mut self) -> &mut Vec<Item> {
        Arc::make_mut(&mut self.items)
    }

    pub fn new(background: Background) -> Self {
        Self { key: None, background, image: None, source_extent: None, pdf_page: None, pdf_text: None, flipchart_origin: None, items: Arc::default() }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Document {
    pub version: u32,
    pub title: String,
    pub pages: Vec<Page>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub import_note: Option<String>,
    #[serde(default)]
    pub import_warning: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pdf_source: Option<Arc<str>>,
}

impl Document {
    pub fn empty() -> Self {
        Self {
            version: 1, title: "Tableau sans titre".into(), pages: vec![Page::new(Background::White)],
            import_note: None, import_warning: false, pdf_source: None,
        }
    }

    pub fn validate(&self) -> Result<(), &'static str> {
        if self.version != 1 {
            return Err("Cette version du format TBI-Wan est inconnue.");
        }
        if self.pages.is_empty() || self.pages.len() > 200 {
            return Err("Le tableau doit contenir entre 1 et 200 pages.");
        }
        if self.title.trim().is_empty() || self.title.chars().count() > 90 {
            return Err("Le tableau doit avoir un titre de 1 à 90 caractères.");
        }
        if self.pages.iter().any(|page| page.source_extent.is_some_and(|[min, max]| {
            !valid_point(min) || !valid_point(max) || min.x >= max.x || min.y >= max.y
        })) {
            return Err("Le tableau contient une page de taille invalide.");
        }
        if self.pages.iter().any(|page| page.pdf_page.is_some_and(|number| {
            self.pdf_source.is_none() || page.source_extent.is_none() || !(1..=200).contains(&number)
        })) {
            return Err("Le tableau contient une référence PDF invalide.");
        }
        let mut pending = self.pages.iter().flat_map(|page| page.items.iter().map(|item| (item, 0))).collect::<Vec<_>>();
        while let Some((item, depth)) = pending.pop() {
            if depth > 16 { return Err("Le tableau contient trop de groupes imbriqués."); }
            let rotation_valid = match item {
                Item::Rotated { item, center, radians } => valid_point(*center)
                    && radians.is_finite() && !matches!(**item, Item::Rotated { .. }),
                _ => true,
            };
            if !rotation_valid {
                return Err("La rotation d’un objet est invalide.");
            }
            let valid = match item.unrotated() {
                Item::Stroke { points, width, .. } => !points.is_empty() && valid_metric(*width, 250.0)
                    && points.iter().copied().all(valid_point),
                Item::Vector { points, width, outline, .. } => (2..=100_000).contains(&points.len())
                    && outline.breaks.windows(2).all(|pair| pair[0] < pair[1])
                    && outline.breaks.iter().all(|&offset| offset > 0 && offset < points.len())
                    && (0.0..=250.0).contains(width) && points.iter().copied().all(valid_point),
                Item::Shape { start, end, width, .. } => valid_point(*start) && valid_point(*end)
                    && valid_metric(*width, 250.0),
                Item::Text { position, text, size, style, .. } => valid_point(*position)
                    && text.chars().count() <= 8000 && valid_metric(*size, 200.0)
                    && style.as_ref().is_none_or(|style| valid_metric(style.width, 10_000.0) && valid_metric(style.height, 10_000.0)
                        && style.spans.windows(2).all(|pair| pair[0].end <= pair[1].start)
                        && style.spans.iter().all(|span| span.start < span.end && text.is_char_boundary(span.start)
                            && text.is_char_boundary(span.end) && valid_metric(span.format.size, 200.0))),
                Item::Raster { start, end, image, placement } => valid_point(*start) && valid_point(*end)
                    && start.x < end.x && start.y < end.y && !image.is_empty()
                    && placement.as_ref().is_none_or(|placement| {
                        [placement.origin, placement.across, placement.down, placement.viewport[0], placement.viewport[1]]
                            .into_iter().all(valid_point)
                    }),
                Item::Table { start, end, rows, columns, width, cells, .. } => valid_point(*start) && valid_point(*end)
                    && end.x > start.x && end.y > start.y && valid_metric(*width, 25.0)
                    && (1..=24).contains(rows) && (1..=24).contains(columns)
                    && cells.iter().all(|(index, text)| *index < u16::from(*rows) * u16::from(*columns) && text.chars().count() <= 240),
                Item::Panel { start, end, activity, appearance, .. } => valid_point(*start) && valid_point(*end)
                    && start.x < end.x && start.y < end.y
                    && appearance.as_ref().is_none_or(|style|
                        (8.0..=96.0).contains(&style.size) && style.label.chars().count() <= 160)
                    && match activity {
                        Some(Activity::Media { name, data, .. }) => name.chars().count() <= 90 && data.len() <= 32 * 1024 * 1024,
                        Some(Activity::Card { pair, label } | Activity::Container { pair, label }) => (1..=99).contains(pair)
                            && !label.trim().is_empty() && label.chars().count() <= 90,
                        _ => true,
                    },
                Item::Collection { members, grouped, .. } => {
                    pending.extend(members.iter().map(|member| (member, depth + 1)));
                    if *grouped { members.len() >= 2 } else { members.len() == 1 }
                }
                Item::Rotated { .. } => unreachable!(),
            };
            if !valid {
                return Err("Le tableau contient un objet invalide.");
            }
        }
        Ok(())
    }
}

fn valid_metric(value: f32, max: f32) -> bool {
    value.is_finite() && value > 0.0 && value <= max
}

fn valid_point(point: Point) -> bool {
    point.x.abs() <= 10_000.0 && point.y.abs() <= 10_000.0
}
