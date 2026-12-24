use crate::{
    document::{Activity, Background, Document, Hatch, HEIGHT, ImportedTextStyle, Item, Page, Point, Shape, TextAlignment, WIDTH},
    render::{self, PaperMark, Renderer, View},
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use lopdf::{Dictionary, Document as Pdf, Object, ObjectId, Stream, dictionary};
use std::{collections::{HashMap, HashSet}, fmt::Write as _, io, path::Path, sync::Arc};
use tiny_skia::{Path as Outline, PathBuilder, PathSegment};

mod fonts;

fn invalid(error: impl std::fmt::Display) -> io::Error {
    io::Error::other(error.to_string())
}

pub fn export(path: &Path, board: &Document, renderer: &Renderer) -> io::Result<()> {
    board.validate().map_err(invalid)?;
    let parent = path.parent().filter(|part| !part.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let mut temporary = tempfile::NamedTempFile::new_in(parent)?;
    build(board, renderer)?.save_to(temporary.as_file_mut())?;
    temporary.as_file().sync_all()?;
    temporary.persist(path).map_err(|error| error.error)?;
    Ok(())
}

fn build(board: &Document, renderer: &Renderer) -> io::Result<Pdf> {
    let uses_source = board.pages.iter().any(|page| page.pdf_page.is_some());
    let mut pdf = if uses_source {
        let data = STANDARD.decode(board.pdf_source.as_deref().ok_or_else(|| invalid("PDF source absent."))?).map_err(invalid)?;
        let pdf = Pdf::load_mem(&data).map_err(invalid)?;
        if pdf.is_encrypted() { return Err(invalid("Le PDF est protégé par mot de passe.")); }
        pdf
    } else {
        let mut pdf = Pdf::with_version("1.7");
        let catalog = pdf.add_object(dictionary! { "Type" => "Catalog" });
        pdf.trailer.set("Root", catalog);
        pdf
    };
    if pdf.version.as_str() < "1.4" { pdf.version = "1.4".into(); }
    let source_pages = if uses_source { pdf.get_pages() } else { Default::default() };
    let original_tree = pdf.catalog().map_err(invalid)?.get(b"Pages").and_then(Object::as_reference).ok();
    let tree = original_tree.unwrap_or_else(|| pdf.new_object_id());
    let mut canvas = Export { pdf, fonts: fonts::Fonts::default(), images: HashMap::new(), alpha: HashMap::new(), renderer };
    let mut used = HashSet::new();
    let pages = board.pages.iter().map(|page| {
        let source = page.pdf_page.map(|number| {
            source_pages.get(&number).copied().ok_or_else(|| invalid(format!("Page {number} du PDF source introuvable.")))
        }).transpose()?;
        let id = source.filter(|id| used.insert(*id)).unwrap_or_else(|| canvas.pdf.new_object_id());
        let properties = source.map(|source| page_properties(&canvas.pdf, source)).transpose()?;
        Ok((id, properties))
    }).collect::<io::Result<Vec<_>>>()?;
    let destinations = board.pages.iter().zip(&pages).filter_map(|(page, (id, _))| Some((page.key?, *id))).collect();
    let original_order = source_pages.values().copied().eq(pages.iter().map(|(id, _)| *id));
    for (page, (id, properties)) in board.pages.iter().zip(pages.iter()) {
        canvas.page(page, *id, tree, properties.as_ref(), &destinations, original_order)?;
    }
    canvas.fonts.finish(&mut canvas.pdf)?;
    if !original_order {
        canvas.pdf.set_object(tree, dictionary! {
            "Type" => "Pages",
            "Count" => pages.len() as i64,
            "Kids" => pages.iter().map(|(id, _)| Object::Reference(*id)).collect::<Vec<_>>(),
        });
        canvas.pdf.catalog_mut().map_err(invalid)?.set("Pages", tree);
        // Page labels index positions rather than page objects.
        canvas.pdf.catalog_mut().map_err(invalid)?.remove(b"PageLabels");
    }
    canvas.pdf.prune_objects();
    Ok(canvas.pdf)
}

fn page_properties(pdf: &Pdf, id: ObjectId) -> io::Result<Dictionary> {
    let mut page = pdf.get_dictionary(id).map_err(invalid)?.clone();
    let mut parent = page.get(b"Parent").and_then(Object::as_reference).ok();
    let mut seen = HashSet::new();
    while let Some(id) = parent {
        if !seen.insert(id) || seen.len() > 200 { return Err(invalid("Arbre des pages PDF invalide.")); }
        let node = pdf.get_dictionary(id).map_err(invalid)?;
        for key in [b"Resources".as_slice(), b"MediaBox", b"CropBox", b"Rotate", b"UserUnit"] {
            if !page.has(key) && let Ok(value) = node.get(key) { page.set(key, value.clone()); }
        }
        parent = node.get(b"Parent").and_then(Object::as_reference).ok();
    }
    Ok(page)
}

#[derive(Clone, Copy)]
struct Matrix { a: f32, b: f32, c: f32, d: f32, x: f32, y: f32 }

impl Matrix {
    fn apply(self, p: Point) -> Point {
        point(self.a * p.x + self.c * p.y + self.x, self.b * p.x + self.d * p.y + self.y)
    }

    fn emit(self, out: &mut String) {
        let Self { a, b, c, d, x, y } = self;
        let _ = writeln!(out, "{a:.6} {b:.6} {c:.6} {d:.6} {x:.6} {y:.6} cm");
    }
}

fn point(x: f32, y: f32) -> Point { Point { x, y } }

fn source_matrix(pdf: &Pdf, page: &Dictionary, [min, max]: [Point; 2]) -> io::Result<Matrix> {
    let rectangle = |key| -> Option<[f32; 4]> {
        let values = page.get_deref(key, pdf).ok()?.as_array().ok()?;
        let [a,b,c,d] = values.as_slice() else { return None };
        let rect = [a.as_float().ok()?, b.as_float().ok()?, c.as_float().ok()?, d.as_float().ok()?];
        rect.iter().all(|v| v.is_finite()).then_some(rect)
    };
    let media = rectangle(b"MediaBox").ok_or_else(|| invalid("Dimensions de la page PDF illisibles."))?;
    let crop = rectangle(b"CropBox").unwrap_or(media);
    let [l, b, r, t] = [crop[0].max(media[0]), crop[1].max(media[1]), crop[2].min(media[2]), crop[3].min(media[3])];
    let (w,h) = (r - l, t - b);
    if w <= 0.0 || h <= 0.0 { return Err(invalid("Zone de rognage PDF invalide.")); }
    let size = max - min;
    let rotation = page.get_deref(b"Rotate", pdf).and_then(Object::as_i64).unwrap_or(0).rem_euclid(360);
    let (a,b,c,d,x,y) = match rotation {
        90 => (0.0, h / size.x, w / size.y, 0.0, l, b),
        180 => (-w / size.x, 0.0, 0.0, h / size.y, r, b),
        270 => (0.0, -h / size.x, -w / size.y, 0.0, r, t),
        _ => (w / size.x, 0.0, 0.0, -h / size.y, l, t),
    };
    Ok(Matrix { a, b, c, d, x: x - a * min.x - c * min.y, y: y - b * min.x - d * min.y })
}

struct Export<'a> {
    pdf: Pdf,
    fonts: fonts::Fonts,
    renderer: &'a Renderer,
    images: HashMap<Arc<str>, ObjectId>,
    alpha: HashMap<u8, ObjectId>,
}

#[derive(Default)]
struct Content {
    commands: String,
    resources: Dictionary,
    links: Vec<(u64, [Point; 4])>,
}

impl Content {
    fn resource(&mut self, kind: &str, id: ObjectId) -> String {
        let name = format!("TBIWan{kind}{}", id.0);
        if !self.resources.has(kind.as_bytes()) { self.resources.set(kind, Dictionary::new()); }
        if let Ok(Object::Dictionary(group)) = self.resources.get_mut(kind.as_bytes()) { group.set(name.as_str(), id); }
        name
    }

    fn image(&mut self, id: ObjectId, origin: Point, across: Point, down: Point) {
        let name = self.resource("XObject", id);
        self.commands.push_str("q\n");
        // PDF images start at the upper edge of their unit square.
        Matrix { a: across.x, b: across.y, c: -down.x, d: -down.y, x: origin.x + down.x, y: origin.y + down.y }.emit(&mut self.commands);
        let _ = writeln!(self.commands, "/{name} Do\nQ");
    }
}

impl Export<'_> {
    fn page(&mut self, page: &Page, id: ObjectId, tree: ObjectId, source: Option<&Dictionary>,
            destinations: &HashMap<u64, ObjectId>, original_order: bool) -> io::Result<()> {
        if source.is_some() && page.items.is_empty() && original_order { return Ok(()); }
        let [min, max] = self.renderer.page_bounds(page);
        let size = max - min;
        let mut properties = source.cloned().unwrap_or_else(|| dictionary! {
            "Type" => "Page", "MediaBox" => vec![0.into(), 0.into(), (size.x * 0.75).into(), (size.y * 0.75).into()],
        });
        if !original_order { properties.set("Parent", tree); }
        let transform = if let Some(extent) = page.source_extent.filter(|_| source.is_some()) {
            source_matrix(&self.pdf, &properties, extent)?
        } else {
            Matrix { a: 0.75, b: 0.0, c: 0.0, d: -0.75, x: -min.x * 0.75, y: max.y * 0.75 }
        };
        let mut content = Content::default();
        content.commands.push_str("q\n1 J 1 j\n");
        transform.emit(&mut content.commands);
        if source.is_none() {
            if let Some(encoded) = &page.image {
                let [start,end] = page.source_extent.unwrap_or([point(0.0, 0.0), point(WIDTH as f32, HEIGHT as f32)]);
                let asset = self.asset(encoded)?;
                content.image(asset, start, point(end.x - start.x, 0.0), point(0.0, end.y - start.y));
            } else if matches!(page.background, Background::Orbit | Background::StellarNavigation) {
                let view = View::new(min, size, 1.0, (size.x.ceil().clamp(1.0, 4096.0) as u32, size.y.ceil().clamp(1.0, 4096.0) as u32));
                let paper = self.renderer.paper_view(page.background, None, view);
                let w = paper.width() as f32;
                let h = paper.height() as f32;
                let asset = self.pixmap(paper)?;
                content.image(asset, min, point(w, 0.0), point(0.0, h));
            } else {
                let mut labels = Vec::new();
                self.renderer.paper_marks(page.background, |mark| match mark {
                    PaperMark::Line(a, b, color, width) => {
                        stroke(&mut content.commands, color, width);
                        polyline(&mut content.commands, &[a,b]);
                        content.commands.push_str("S\n");
                    }
                    PaperMark::Dot(at, radius, color) => {
                        if let Some(dot) = PathBuilder::from_circle(at.x, at.y, radius) {
                            ink(&mut content.commands, color, false);
                            outline(&mut content.commands, &dot);
                            content.commands.push_str("f\n");
                        }
                    }
                    PaperMark::Label(at, text, color, size) => labels.push((at, text, color, size)),
                });
                for (at, text, color, size) in labels { self.text(&mut content, at, &text, color, size, None)?; }
            }
        }
        for item in page.items.iter() { self.item(item, &mut content, &|p| p)?; }
        content.commands.push_str("Q\n");
        if source.is_none() || !page.items.is_empty() {
            let mut resources = properties.get_deref(b"Resources", &self.pdf).and_then(Object::as_dict).cloned().unwrap_or_default();
            for (key, additions) in content.resources.iter() {
                let mut group = resources.get_deref(key, &self.pdf).and_then(Object::as_dict).cloned().unwrap_or_default();
                if let Ok(additions) = additions.as_dict() {
                    for (name, value) in additions.iter() {
                        if group.has(name) { return Err(invalid("Un nom de ressource PDF source entre en conflit avec un ajout du tableau.")); }
                        group.set(name.clone(), value.clone());
                    }
                }
                resources.set(key.clone(), group);
            }
            properties.set("Resources", resources);
            let mut contents = properties.get_deref(b"Contents", &self.pdf).and_then(Object::as_array).cloned()
                .unwrap_or_else(|_| properties.get(b"Contents").ok().cloned().into_iter()
                    .filter(|value| matches!(value, Object::Stream(_) | Object::Reference(_))).collect());
            if !contents.is_empty() {
                contents.insert(0, self.pdf.add_object(Stream::new(Dictionary::new(), b"q\n".to_vec())).into());
                contents.push(self.pdf.add_object(Stream::new(Dictionary::new(), b"\nQ\n".to_vec())).into());
            }
            contents.push(self.pdf.add_object(compressed(Dictionary::new(), content.commands.into_bytes())?).into());
            properties.set("Contents", contents);
        }
        if !content.links.is_empty() {
            let mut annotations = properties.get_deref(b"Annots", &self.pdf).and_then(Object::as_array).cloned().unwrap_or_default();
            for (target, corners) in content.links {
                let Some(&target) = destinations.get(&target) else { continue };
                let corners = corners.map(|p| transform.apply(p));
                let [left, bottom, right, top] = corners.iter().fold([f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY], |r, p| {
                    [r[0].min(p.x), r[1].min(p.y), r[2].max(p.x), r[3].max(p.y)]
                });
                let link = self.pdf.add_object(dictionary! {
                    "Type" => "Annot", "Subtype" => "Link", "P" => id,
                    "Rect" => vec![left.into(), bottom.into(), right.into(), top.into()],
                    "Border" => vec![0.into(), 0.into(), 0.into()], "Dest" => vec![Object::Reference(target), Object::Name(b"Fit".to_vec())],
                });
                annotations.push(link.into());
            }
            if !annotations.is_empty() { properties.set("Annots", annotations); }
        }
        self.pdf.set_object(id, properties);
        Ok(())
    }

    fn opacity(&mut self, alpha: u8, content: &mut Content) {
        if alpha == 255 { return; }
        let id = *self.alpha.entry(alpha).or_insert_with(|| {
            let opacity = f32::from(alpha) / 255.0;
            self.pdf.add_object(dictionary! { "Type" => "ExtGState", "CA" => opacity, "ca" => opacity })
        });
        let name = content.resource("ExtGState", id);
        let _ = writeln!(content.commands, "/{name} gs");
    }

    fn item(&mut self, item: &Item, content: &mut Content, map_link: &dyn Fn(Point) -> Point) -> io::Result<()> {
        content.commands.push_str("q\n");
        match item {
            Item::Collection { members, .. } => for member in members { self.item(member, content, map_link)?; },
            Item::Table { .. } => for member in crate::table::objects(item, self.renderer) {
                self.item(&member, content, map_link)?;
            },
            Item::Rotated { item, center, radians } => {
                let (s,c) = radians.sin_cos();
                let origin = Point::default().rotate(*center, *radians);
                Matrix { a: c, b: s, c: -s, d: c, x: origin.x, y: origin.y }.emit(&mut content.commands);
                self.item(item, content, &|p| map_link(p.rotate(*center, *radians)))?;
            }
            Item::Stroke { points, color, width, marker } => {
                self.opacity(if *marker { 82 } else { 255 }, content);
                if let [point] = points.as_slice() {
                    ink(&mut content.commands, *color, false);
                    if let Some(circle) = PathBuilder::from_circle(point.x, point.y, width / 2.0) {
                        outline(&mut content.commands, &circle);
                        content.commands.push_str("f\n");
                    }
                } else {
                    stroke(&mut content.commands, *color, *width);
                    if self.renderer.smooth_ink.get() && points.len() > 2
                        && let Some(smooth) = render::smooth_path(points) {
                        outline(&mut content.commands, &smooth);
                    } else { polyline(&mut content.commands, points); }
                    content.commands.push_str("S\n");
                }
            }
            Item::Shape { shape, start, end, color, width, fill, hatch } => {
                if let Some(path) = render::closed_shape(*shape, *start, *end) {
                    if let Some(color) = fill { self.fill(content, &path, *color, 255, *hatch); }
                    stroke(&mut content.commands, *color, *width);
                    outline(&mut content.commands, &path);
                    content.commands.push_str("S\n");
                } else {
                    self.open_shape(content, item, *shape, *start, *end, *color, *width)?;
                }
            }
            Item::Vector { points, stroke: [r,g,b,a], width, fill: [fr,fg,fb,fa], outline: style } => {
                let mut path = PathBuilder::new();
                for part in style.contours(points) {
                    if let Some((first, rest)) = part.split_first() {
                        path.move_to(first.x, first.y);
                        for p in rest { path.line_to(p.x, p.y); }
                        if part.len() > 2 && part.last() == Some(first) { path.close(); }
                    }
                }
                if let Some(path) = path.finish() {
                    self.fill(content, &path, [*fr,*fg,*fb], *fa, style.hatch);
                    if *a != 0 && *width > 0.0 {
                        self.opacity(*a, content);
                        stroke(&mut content.commands, [*r,*g,*b], *width);
                        let pattern: &[f32] = match style.pen {
                            2 => &[3.0,2.0], 3 => &[1.0,2.0], 4 => &[4.0,2.0,1.0,2.0],
                            5 => &[4.0,2.0,1.0,2.0,1.0,2.0], _ => &[],
                        };
                        if !pattern.is_empty() {
                            let dash = pattern.iter().map(|n| format!("{:.3}", n * width.max(3.0))).collect::<Vec<_>>().join(" ");
                            let _ = writeln!(content.commands, "[{dash}] 0 d");
                        }
                        outline(&mut content.commands, &path);
                        content.commands.push_str("S\n");
                    }
                }
            }
            Item::Text { position, text, color, size, style } => self.text(content, *position, text, *color, *size, style.as_ref())?,
            Item::Raster { .. } => {
                if let Some((encoded, placement)) = item.raster_geometry() {
                    let asset = self.asset(encoded)?;
                    content.image(asset, placement.origin, placement.across, placement.down);
                }
            }
            Item::Panel { start, end, color, activity, appearance } => {
                if let Some(action) = activity {
                    let fill = appearance.as_ref().map_or(*color, |style| style.fill);
                    let rgb = appearance.as_ref().map_or([26, 51, 76], |style| style.ink);
                    let border = fill.map(|v| (f32::from(v) * 0.78) as u8);
                    if let Some(path) = render::closed_shape(Shape::RoundedRectangle, *start, *end) {
                        self.fill(content, &path, fill, 255, Hatch::Solid);
                        stroke(&mut content.commands, border, 1.0);
                        outline(&mut content.commands, &path);
                        content.commands.push_str("S\n");
                    }
                    let extent = *end - *start;
                    let label = appearance.as_ref().map_or_else(|| action.label(), |style| style.label.as_str());
                    let size = appearance.as_ref().map_or(22.0, |style| style.size).min(extent.y * 0.66);
                    let size = size * ((extent.x - 12.0).max(0.0) / self.renderer.text_width(label, size).max(1.0)).min(1.0);
                    if size >= 2.0 {
                        let style = ImportedTextStyle { width: extent.x, height: extent.y, bold: appearance.as_ref().is_none_or(|style| style.bold),
                            family: "Segoe UI".into(), italic: false, underline: false, alignment: TextAlignment::Center,
                            equation: false, spans: Vec::new(), native_layout: None };
                        self.text(content, start.offset(point(0.0, (extent.y - size * 1.28) / 2.0)), label, rgb, size, Some(&style))?;
                    }
                    if let Activity::PageLink { target } = action {
                        content.links.push((*target, [*start, point(end.x, start.y), *end, point(start.x, end.y)].map(map_link)));
                    }
                } else {
                    ink(&mut content.commands, *color, false);
                    let _ = writeln!(content.commands, "{:.4} {:.4} {:.4} {:.4} re f", start.x, start.y, end.x - start.x, end.y - start.y);
                }
            }
        }
        content.commands.push_str("Q\n");
        Ok(())
    }

    fn open_shape(&mut self, content: &mut Content, item: &Item, shape: Shape, start: Point, end: Point,
                  color: [u8; 3], width: f32) -> io::Result<()> {
        let out = &mut content.commands;
        stroke(out, color, width);
        match shape {
            Shape::Line | Shape::DashedLine | Shape::Arrow | Shape::DashedArrow => {
                if matches!(shape, Shape::Arrow | Shape::DashedArrow) {
                    polyline(out, &render::arrow_head(start, end, width));
                    out.push_str("S\n");
                }
                if matches!(shape, Shape::DashedLine | Shape::DashedArrow) {
                    for (a,b) in render::dashed_segments(start, end, width) { polyline(out, &[a,b]); }
                } else { polyline(out, &[start, end]); }
                out.push_str("S\n");
            }
            Shape::Curve | Shape::Zigzag if start.distance(end) >= 1.0 => {
                let v = end - start;
                let at = |t: f32, bend: f32| start.offset(point(v.x * t - v.y * 0.21 * bend, v.y * t + v.x * 0.21 * bend));
                if shape == Shape::Curve {
                    let control = at(0.5, 2.0);
                    emit_point(out, start, "m");
                    quadratic(out, start, control, end);
                } else { polyline(out, &[start, at(0.25, 1.0), at(0.5, -1.0), at(0.75, 1.0), end]); }
                out.push_str("S\n");
            }
            Shape::Compass => {
                if let Some(circle) = PathBuilder::from_circle(start.x, start.y, start.distance(end)) {
                    outline(out, &circle);
                    out.push_str("S\n");
                }
                if let Some(dot) = PathBuilder::from_circle(start.x, start.y, width.max(3.0) * 0.75) {
                    ink(out, color, false);
                    outline(out, &dot);
                    out.push_str("f\n");
                }
            }
            Shape::Ruler | Shape::Protractor => {
                let view = View::new(Point::default(), point(WIDTH as f32, HEIGHT as f32), 2.0, (WIDTH, HEIGHT));
                let (asset, origin, size) = self.renderer.sprite(item, view);
                let image = self.pixmap(asset)?;
                content.image(image, origin, point(size.x, 0.0), point(0.0, size.y));
            }
            _ => {}
        }
        Ok(())
    }

    fn fill(&mut self, content: &mut Content, path: &Outline, color: [u8; 3], alpha: u8, hatch: Hatch) {
        if alpha == 0 { return; }
        content.commands.push_str("q\n");
        self.opacity(alpha, content);
        outline(&mut content.commands, path);
        if hatch == Hatch::Solid {
            ink(&mut content.commands, color, false);
            content.commands.push_str("f*\n");
        } else {
            content.commands.push_str("W* n\n");
            stroke(&mut content.commands, color, 1.45);
            let bounds = path.bounds();
            let step = self.renderer.hatch_spacing.get().max(8) as f32;
            let height = bounds.height();
            let mut x = bounds.left() - height;
            while x <= bounds.right() {
                polyline(&mut content.commands, &[point(x, bounds.bottom()), point(x + height, bounds.top())]);
                if hatch == Hatch::Crossed {
                    polyline(&mut content.commands, &[point(x, bounds.top()), point(x + height, bounds.bottom())]);
                }
                x += step;
            }
            content.commands.push_str("S\n");
        }
        content.commands.push_str("Q\n");
    }

    fn text(&mut self, content: &mut Content, position: Point, text: &str, color: [u8; 3], size: f32,
            style: Option<&ImportedTextStyle>) -> io::Result<()> {
        if text.is_empty() { return Ok(()); }
        if style.is_some_and(|style| style.equation) {
            let layout = self.renderer.equation_layout(text, size);
            for glyph in layout.glyphs {
                let style = ImportedTextStyle { family: "Times New Roman".into(), italic: glyph.italic, ..plain_style(glyph.size) };
                self.text(content, position.offset(glyph.at), &glyph.text, color, glyph.size, Some(&style))?;
            }
            stroke(&mut content.commands, color, (size * 0.048).max(1.0));
            for rule in layout.rules { polyline(&mut content.commands, &rule.map(|p| p.offset(position))); }
            content.commands.push_str("S\n");
            return Ok(());
        }
        if let Some(style) = style && let Some(native) = style.native_for(text, color) {
            let sx = native.x_units_per_width * style.width;
            let sy = native.y_units_per_size * size;
            for run in &native.runs {
                let baseline = position.offset(point((run.baseline.x - native.rect[0]) * sx, (run.baseline.y - native.rect[1]) * sy));
                let size = (run.points * (96.0 / 72.0) * sy).clamp(1.0, 200.0);
                let family = if run.family.is_empty() { &style.family } else { &run.family };
                self.fonts.draw(&mut self.pdf, content, run, family, baseline, size, None)?;
            }
        } else {
            let plain;
            let style = if let Some(style) = style { style } else { plain = plain_style(size); &plain };
            let runs = self.renderer.native_runs(text, size, color, style);
            for run in &runs {
                self.fonts.draw(&mut self.pdf, content, run, &run.family,
                    position.offset(run.baseline), run.points * (96.0 / 72.0), Some(run.advance))?;
            }
        }
        Ok(())
    }

    fn asset(&mut self, encoded: &Arc<str>) -> io::Result<ObjectId> {
        if let Some(&id) = self.images.get(encoded) { return Ok(id); }
        let bytes = STANDARD.decode(encoded.as_bytes()).map_err(invalid)?;
        let pixmap = render::decode_image(&bytes).map_err(invalid)?;
        let id = self.pixmap(pixmap)?;
        self.images.insert(Arc::clone(encoded), id);
        Ok(id)
    }

    fn pixmap(&mut self, picture: tiny_skia::Pixmap) -> io::Result<ObjectId> {
        let (w,h) = (picture.width(), picture.height());
        let mut pixels = Vec::with_capacity(w as usize * h as usize * 3);
        let mut opacity = Vec::with_capacity(w as usize * h as usize);
        let mut transparent = false;
        for pixel in picture.pixels() {
            let pixel = pixel.demultiply();
            pixels.extend([pixel.red(), pixel.green(), pixel.blue()]);
            opacity.push(pixel.alpha());
            transparent |= pixel.alpha() < 255;
        }
        let mut picture = image_properties(w, h, "DeviceRGB");
        if transparent {
            let mask = self.pdf.add_object(compressed(image_properties(w, h, "DeviceGray"), opacity)?);
            picture.set("SMask", mask);
        }
        Ok(self.pdf.add_object(compressed(picture, pixels)?))
    }
}

fn plain_style(size: f32) -> ImportedTextStyle {
    ImportedTextStyle {
        width: 10_000.0, height: size, bold: false, family: "Segoe UI".into(),
        italic: false, underline: false, alignment: TextAlignment::Left,
        equation: false, spans: Vec::new(), native_layout: None,
    }
}

fn image_properties(width: u32, height: u32, color: &str) -> Dictionary {
    dictionary! {
        "Type" => "XObject", "Subtype" => "Image", "ColorSpace" => Object::Name(color.as_bytes().to_vec()),
        "BitsPerComponent" => 8, "Width" => (width as i64), "Height" => (height as i64), "Interpolate" => true,
    }
}

fn compressed(properties: Dictionary, bytes: Vec<u8>) -> io::Result<Stream> {
    let mut stream = Stream::new(properties, bytes);
    stream.compress().map_err(invalid)?;
    Ok(stream)
}

fn ink(out: &mut String, [r,g,b]: [u8; 3], stroke: bool) {
    let operator = if stroke { "RG" } else { "rg" };
    let _ = writeln!(out, "{:.5} {:.5} {:.5} {operator}", f32::from(r) / 255.0, f32::from(g) / 255.0, f32::from(b) / 255.0);
}

fn stroke(out: &mut String, rgb: [u8; 3], width: f32) {
    ink(out, rgb, true);
    let _ = writeln!(out, "{width:.4} w");
}

fn emit_point(out: &mut String, p: Point, operator: &str) {
    let _ = writeln!(out, "{:.4} {:.4} {operator}", p.x, p.y);
}

fn polyline(out: &mut String, points: &[Point]) {
    if let Some((first, rest)) = points.split_first() {
        emit_point(out, *first, "m");
        for p in rest { emit_point(out, *p, "l"); }
    }
}

fn cubic(out: &mut String, a: Point, b: Point, end: Point) {
    let _ = writeln!(out, "{:.4} {:.4} {:.4} {:.4} {:.4} {:.4} c", a.x, a.y, b.x, b.y, end.x, end.y);
}

fn quadratic(out: &mut String, start: Point, control: Point, end: Point) {
    let near = |p: Point| point(p.x + (control.x - p.x) * (2.0 / 3.0), p.y + (control.y - p.y) * (2.0 / 3.0));
    cubic(out, near(start), near(end), end);
}

fn outline(out: &mut String, path: &Outline) {
    let (mut current, mut start) = (Point::default(), Point::default());
    for segment in path.segments() {
        let p = |p: tiny_skia::Point| point(p.x, p.y);
        match segment {
            PathSegment::MoveTo(to) => { start = p(to); current = start; emit_point(out, current, "m"); }
            PathSegment::LineTo(to) => { current = p(to); emit_point(out, current, "l"); }
            PathSegment::QuadTo(control, to) => { quadratic(out, current, p(control), p(to)); current = p(to); }
            PathSegment::CubicTo(a, b, to) => { current = p(to); cubic(out, p(a), p(b), current); }
            PathSegment::Close => { current = start; out.push_str("h\n"); }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> Pdf {
        let mut pdf = Pdf::with_version("1.7");
        let parent = pdf.new_object_id();
        let pages = [pdf.new_object_id(), pdf.new_object_id()];
        let body = pdf.add_object(Stream::new(Dictionary::new(), b"BT /F1 14 Tf 50 90 Td (Source searchable) Tj ET\n20 40 m 90 40 l S".to_vec()));
        let font = pdf.add_object(dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica" });
        let link = pdf.add_object(dictionary! { "Subtype" => "Link", "Rect" => vec![45.into(),70.into(),180.into(),95.into()],
            "Dest" => vec![Object::Reference(pages[1]), Object::Name(b"Fit".to_vec())] });
        pdf.set_object(pages[0], dictionary! { "Type" => "Page", "Parent" => parent, "Contents" => body, "Rotate" => 90,
            "Annots" => vec![Object::Reference(link)] });
        pdf.set_object(pages[1], dictionary! { "Type" => "Page", "Parent" => parent });
        pdf.set_object(parent, dictionary! {"Type" => "Pages", "Count" => 2, "MediaBox" => vec![0.into(),0.into(),300.into(),150.into()],
            "CropBox" => vec![10.into(),10.into(),280.into(),135.into()],
            "Resources" => dictionary! { "Font" => dictionary! { "F1" => font } },
            "Kids" => pages.map(Object::Reference).to_vec() });
        let root = pdf.add_object(dictionary! { "Type" => "Catalog", "Pages" => parent });
        pdf.trailer.set("Root", root);
        pdf
    }

    #[test]
    fn native_pages_keep_contents_rotation_and_links_after_reorder() {
        let mut original = fixture();
        let source_page = original.get_pages()[&1];
        let original_stream = original.get_page_contents(source_page)[0];
        let bytes = original.get_object(original_stream).unwrap().as_stream().unwrap().content.clone();
        let mut serialized = Vec::new();
        original.save_to(&mut serialized).unwrap();
        let mut board = Document::empty();
        board.pdf_source = Some(STANDARD.encode(serialized).into());
        board.pages = (1..=2).map(|id| Page { pdf_page: Some(id), source_extent: Some([point(100.0, 0.0), point(500.0, 810.0)]),
            ..Page::new(Background::White) }).collect();
        board.pages[0].items_mut().push(Item::Shape { shape: Shape::Line, start: point(125.0, 50.0), end: point(400.0, 200.0),
            color: [255, 0, 0], width: 3.0, fill: None, hatch: Hatch::Solid });
        board.pages.swap(0, 1);
        let pdf = build(&board, &Renderer::new()).unwrap();
        assert_eq!(pdf.get_pages()[&2], source_page);
        assert!(pdf.get_page_contents(source_page).contains(&original_stream));
        assert_eq!(pdf.get_object(original_stream).unwrap().as_stream().unwrap().content, bytes);
        assert_eq!(pdf.get_dictionary(source_page).unwrap().get(b"Rotate").unwrap().as_i64().unwrap(), 90);
        assert_eq!(pdf.get_page_annotations(source_page).unwrap()[0].get(b"Dest").unwrap().as_array().unwrap()[0].as_reference().unwrap(), pdf.get_pages()[&1]);
        assert!(pdf.extract_text(&[2]).unwrap().contains("Source searchable"));
    }

    #[cfg(windows)]
    #[test]
    fn unicode_fonts_export_searchable_text_and_vectors() {
        let mut board = Document::empty();
        let items = board.pages[0].items_mut();
        let sample = "Révision : l’élève calcule 5 × 7.";
        items.push(Item::Text { position: point(84.0, 130.0), text: sample.into(), color: [35, 40, 37],
            size: 31.0, style: Some(ImportedTextStyle { width: 650.0, height: 40.0, bold: true, ..plain_style(31.0) }) });
        items.push(Item::Shape { shape: Shape::Ellipse, start: point(260.0, 210.0), end: point(560.0, 470.0),
            color: [50, 90, 150], width: 4.0, fill: Some([234,235,240]), hatch: Hatch::Crossed });
        let renderer = Renderer::new();
        let pdf = build(&board, &renderer).unwrap();
        assert!(pdf.extract_text(&[1]).unwrap().contains(sample));
        let page = pdf.get_pages()[&1];
        assert!(!pdf.get_dictionary(page).unwrap().get(b"Resources").unwrap().as_dict().unwrap().has(b"XObject"));
        if let Some(path) = std::env::var_os("TBIWAN_CHECK_NATIVE_PDF") {
            export(Path::new(&path), &board, &renderer).unwrap();
        }
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "utilise le moteur PDF Windows et un PDF de contrôle"]
    fn pdf_file_roundtrip() {
        let source = std::env::var_os("TBIWAN_TEST_PDF").unwrap();
        let target = std::env::var_os("TBIWAN_TEST_PDF_OUTPUT").unwrap();
        let target = Path::new(&target);
        let (mut board, _, _) = crate::files::open_document(Path::new(&source)).unwrap();
        assert!(board.pages.iter().all(|page| page.pdf_page.is_some() && page.image.is_some()));
        let native = target.with_extension("tbiwan");
        crate::files::save(&native, &board).unwrap();
        board = crate::files::open_document(&native).unwrap().0;
        let [a,b] = board.pages[0].source_extent.unwrap();
        let inner = b - a;
        board.pages[0].items_mut().push(Item::Text {
            position: a.offset(point(inner.x * 0.2, inner.y * 0.54)), text: "Ajout TBI-Wan vérifié".into(),
            color: [255,0,0], size: 30.0, style: None,
        });
        export(target, &board, &Renderer::new()).unwrap();
    }
}
