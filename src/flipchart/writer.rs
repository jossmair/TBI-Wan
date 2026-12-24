use super::{BAMBOO, ENTRY_LIMIT, MAX_ENTRIES, NODE_TREE, bamboo_data_with_limit, bamboo_entries};
use crate::{
    document::{Background, Document, ImportedTextStyle, Item, Page, Point, VectorStyle, WIDTH},
    render::{Renderer, View, decode_image},
};
mod preserve;

use base64::{Engine as _, engine::general_purpose::STANDARD};
use flate2::{Compression, write::ZlibEncoder};
use std::{collections::{BTreeMap, HashMap}, io::Write as _, sync::Arc};

const ORIGINAL_COPY: &str = "tbiwan-original.flipchart";
const EDITABLE_COPY: &str = "tbiwan-document.json";
const EDITABLE_LIMIT: usize = 64 * 1024 * 1024;
const ARCHIVE_LIMIT: usize = 128 * 1024 * 1024;
const CREATED: &str = "Thu Jan 1 00:00:00 2026";
const ROOT: u32 = 100;
const ROOT_NODE: u32 = 101;
const DOC_VERSION: &[u8] = b"QWN0aXZJbnNwaXJlICMyLjguNjY2OTM=";

pub fn open_saved(source: &[u8]) -> Result<Option<Document>, String> {
    let Some(entries) = bamboo_entries(source) else { return Ok(None) };
    let Some(entry) = entries.get(EDITABLE_COPY) else { return Ok(None) };
    if entry.range.end != source.len() {
        return Ok(None);
    }
    let bytes = bamboo_data_with_limit(source, entry, EDITABLE_LIMIT + 8)
        .ok_or("La copie modifiable intégrée à ce Flipchart est illisible.")?;
    let native_fingerprint = fingerprint(&source[..entry.record_start]).to_le_bytes();
    if !bytes.starts_with(&native_fingerprint) {
        return Ok(None);
    }
    let document: Document = serde_json::from_slice(&bytes[8..]).map_err(|error| error.to_string())?;
    document.validate().map_err(str::to_owned)?;
    Ok(Some(document))
}

pub fn original_bytes(source: &[u8]) -> &[u8] {
    if let Some(entries) = bamboo_entries(source)
        && let Some(entry) = entries.get(ORIGINAL_COPY)
        && !entry.compressed && entry.range.len() == entry.unpacked
        && let Some(bytes) = source.get(entry.range.clone())
        && (bytes.starts_with(BAMBOO) || bytes.starts_with(b"PK\x03\x04")) {
        return bytes;
    }
    source
}

pub fn write(document: &Document, renderer: &Renderer) -> Result<Vec<u8>, String> {
    write_with_original(document, renderer, None)
}

pub fn write_with_original(document: &Document, renderer: &Renderer, source: Option<&[u8]>) -> Result<Vec<u8>, String> {
    document.validate().map_err(str::to_owned)?;
    if let Some(source) = source && let Some(preserved) = preserve::attempt(document, renderer, source) {
        return preserved;
    }
    let exact = serde_json::to_vec(document).map_err(|error| error.to_string())?;
    if exact.len() > EDITABLE_LIMIT {
        return Err("La copie modifiable du tableau dépasse 64 Mio.".into());
    }

    let mut writer = Writer { archive: Archive::new(), next_id: ROOT_NODE + 1, images: HashMap::new(), resources: BTreeMap::new() };
    let mut index = header(NODE_TREE);
    node(&mut index, ROOT_NODE, 1, ROOT);
    for (number, page) in document.pages.iter().enumerate() {
        writer.page(renderer, page, number + 1, &mut index)?;
    }
    index.push(b'n');
    let [min, max] = renderer.page_bounds(&document.pages[0]);
    let size = max - min;
    let mut root = Archive::new();
    root.entry("100.io", &stream(1, ROOT, Some(ROOT_NODE), &[
        (1, date()), (2, string("")), (3, number(3, 1)), (4, string("")),
        (5, number(9, 0)), (6, number(3, 0)), (7, writer.resource_catalog()), (8, number(3, writer.next_id)),
        (9, string(&format!("{{00000000-0000-4000-8000-{:012x}}}", fingerprint(&exact) & 0xffff_ffff_ffff))),
        (10, number(2, 0)), (11, number(3, 0)), (12, string(&document.title)),
        (13, null_string()), (14, null_string()), (15, null_string()), (16, number(3, 0)),
        (17, flag(false)), (18, real(22, &[size.x, size.y])),
    ]))?;
    let types = ["Flipchart", "FlipchartPage", "Image", "Text", "Annotation"].map(|v| format!("<objecttype>{v}</objecttype>")).join("");
    let meta = format!(
        "<resourcemetadata xmlns=\"http://www.prometheanworld.com/Inspire/LocalResourceSearch\"><resourcetype>flipchart</resourcetype><title>{}</title>{types}</resourcemetadata>",
        xml(&document.title),
    );
    root.entry("100.xml", meta.as_bytes())?;
    root.entry("101.in", &index)?;
    root.entry("version", DOC_VERSION)?;
    if root.entries + writer.archive.entries + 1 > MAX_ENTRIES {
        return Err("Le Flipchart contient trop de ressources.".into());
    }
    root.data.extend_from_slice(&writer.archive.data[Archive::new().data.len()..]);
    root.entries += writer.archive.entries;
    if let Some(source) = source {
        root.entry(ORIGINAL_COPY, original_bytes(source))?;
    }
    finish(root, exact)
}

fn finish(mut archive: Archive, exact: Vec<u8>) -> Result<Vec<u8>, String> {
    let mut snapshot = fingerprint(&archive.data).to_le_bytes().to_vec();
    snapshot.extend(exact);
    archive.entry(EDITABLE_COPY, &snapshot)?;
    Ok(archive.data)
}

struct Writer {
    archive: Archive,
    next_id: u32,
    images: HashMap<Arc<str>, u32>,
    resources: BTreeMap<u32, Resource>,
}

struct WrittenPage {
    archive: Archive,
    node: u32,
    object: u32,
    background: u32,
    drawings: Vec<u8>,
}

struct Resource {
    catalog_field: u16,
    payload_name: Option<String>,
    references: u32,
}

impl Writer {
    fn register_resource(&mut self, id: u32, catalog_field: u16, payload_name: Option<String>) {
        self.resources.insert(id, Resource { catalog_field, payload_name, references: 1 });
    }

    fn resource_catalog(&self) -> Vec<u8> {
        let mut fields = vec![(1, date())];
        for field in 5..=11 {
            let resources = self.resources.iter().filter(|(_, resource)| resource.catalog_field == field);
            let mut list = vec![127, 0, 3, 0];
            list.extend((resources.clone().count() as u32).to_le_bytes());
            for (&id, resource) in resources {
                list.extend(id.to_le_bytes());
                list.extend(1_u16.to_le_bytes());
                wide(&mut list, &format!("{id}.ir"));
                list.extend(1_u16.to_le_bytes());
                if let Some(name) = &resource.payload_name { wide(&mut list, name); }
                else { list.extend(u32::MAX.to_le_bytes()); }
                // ActivInspire also uses "unknown" for resources without a precomputed digest.
                list.extend(1_u16.to_le_bytes());
                wide(&mut list, "unknown");
                list.extend(resource.references.to_le_bytes());
            }
            fields.push((field, list));
        }
        nested(4, 16, &fields)
    }

    fn id(&mut self) -> u32 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    fn page(&mut self, renderer: &Renderer, page: &Page, number_page: usize, index: &mut Vec<u8>) -> Result<(), String> {
        let data = self.page_objects(renderer, page, number_page, 0.0)?;
        node(index, data.node, 2, data.object);
        index.push(b'n');
        self.archive.entry(&format!("{}.fpg", data.node), &data.archive.data)?;
        self.thumbnail(renderer, page, data.node)
    }

    fn thumbnail(&mut self, renderer: &Renderer, page: &Page, id: u32) -> Result<(), String> {
        let preview = renderer.composite(page, 192).encode_png().map_err(|error| error.to_string())?;
        self.archive.entry(&format!("{id}.thm"), &preview)
    }

    fn page_objects(&mut self, renderer: &Renderer, page: &Page, number_page: usize, order_start: f32) -> Result<WrittenPage, String> {
        let [min, max] = renderer.page_bounds(page);
        let size = max - min;
        let page_id = self.id();
        let page_node = self.id();
        let background_id = self.id();
        let background_node = self.id();
        let mut tree = header(NODE_TREE);
        node(&mut tree, page_node, 2, page_id);
        node(&mut tree, background_node, 29, background_id);
        tree.push(b'n');
        let mut contents = Archive::new();
        contents.entry(&format!("{page_id}.io"), &stream(2, page_id, Some(page_node), &[
            (1, date()), (2, string(&format!("Page {number_page}"))), (3, string("")), (4, string_list_empty()),
            (5, string("")), (6, real(22, &[size.x, size.y])), (7, real(22, &[1.0, 1.0])),
            (11, reference(29, background_id, background_node)), (12, number(2, 4)),
            (13, real(6, &[0.0])), (15, number(3, 0)), (16, number(2, 0)), (17, flag(false)),
            (18, real(20, &[0.0, 0.0, 200.0, 200.0])), (19, number(3, page.items.len() as u32)),
            (20, number(3, 0)), (21, number(3, 0)), (22, number(3, 0)), (23, number(3, 0)),
            (24, number(3, 0)), (25, number(3, 0)), (26, flag(false)), (27, number(2, 0)),
            (28, number(3, 0)), (29, real(26, &[size.x, size.y])), (30, number(2, 0)),
        ]))?;
        contents.entry(&format!("{background_id}.io"), &stream(29, background_id, Some(background_node), &[
            (1, date()), (2, number(2, 0)), (3, ink([255; 3], 255, 0)), (4, reference(0, 0, 0)),
        ]))?;
        if page.background != Background::White || page.image.is_some() {
            let paper = renderer.paper(page.background, page.image.as_deref(), WIDTH);
            let data = paper.encode_png().map_err(|error| error.to_string())?;
            let image = self.picture_resource(data)?;
            self.picture(&mut contents, &mut tree, image, Point::default() - min,
                Point { x: WIDTH as f32, y: crate::document::HEIGHT as f32 }, 0.0, 0.0)?;
        }
        let drawings_start = tree.len();
        let mut flattened = Vec::new();
        for item in page.items.iter() { item.flatten_export(&mut flattened); }
        flattened = flattened.into_iter().flat_map(|item| {
            let mut parts = crate::table::objects(item.unrotated(), renderer);
            if parts.is_empty() { return vec![item]; }
            if let Item::Rotated { center, radians, .. } = item {
                for part in &mut parts { part.rotate_by(center, radians); }
            }
            parts
        }).collect();
        for (index, item) in flattened.iter().enumerate() {
            let order = order_start + index as f32 + 1.0;
            if let Some((image, placement)) = item.raster_geometry() {
                let width = placement.across.x.hypot(placement.across.y);
                let angle = placement.across.y.atan2(placement.across.x);
                let (sin, cos) = angle.sin_cos();
                let height = cos * placement.down.y - sin * placement.down.x;
                if width <= 0.0 || height.abs() < f32::EPSILON
                    || (placement.down.x * cos + placement.down.y * sin).abs() > 0.003 * height.abs()
                {
                    self.rendered_object(renderer, item, min, &mut contents, &mut tree, order)?;
                } else {
                    let resource = self.original(image)?;
                    let at = placement.origin - min;
                    if let Some(video) = &placement.video_mp4 {
                        let bytes = STANDARD.decode(video.as_bytes()).map_err(|error| error.to_string())?;
                        if bytes.get(4..8) != Some(b"ftyp") { return Err("Vidéo MP4 illisible.".into()); }
                        let id = self.id();
                        let name = format!("{id}.mp4");
                        self.register_resource(id, 11, Some(name.clone()));
                        self.archive.entry(&name, &bytes)?;
                        self.archive.entry(&format!("{id}.ir"), &stream(30, id, None, &[
                            (1, date()), (2, number(2, 0)), (3, string(&name)), (4, string("video/mp4")), (5, flag(true)),
                        ]))?;
                        let mut props = drawable("Vidéo", at, [width, height.abs()], angle, height < 0.0, order);
                        props.extend([(38, number(3, resource)), (39, flag(true)), (40, flag(false)), (41, flag(true)),
                            (42, flag(false)), (43, flag(false)), (44, flag(false)), (45, number(3, id)),
                            (46, number(2, 0)), (47, flag(false)), (48, number(2, 0)), (49, number(2, 1))]);
                        self.item(&mut contents, &mut tree, 253, &props)?;
                    } else {
                        self.picture(&mut contents, &mut tree, resource, at, Point { x: width, y: height }, angle, order)?;
                    }
                }
                continue;
            }
            if let Item::Shape { shape: crate::document::Shape::DashedArrow, start, end, color: [r,g,b], width, .. } = item.unrotated() {
                let rotate = |p: Point| match item {
                    Item::Rotated { center, radians, .. } => p.rotate(*center, *radians), _ => p,
                };
                let head = crate::render::arrow_head(*start, *end, *width).map(rotate);
                self.vector(&mut contents, &mut tree, &head, min, [*r,*g,*b,255], *width, [0;4], order, &VectorStyle::default())?;
            }
            let vector = match item.unrotated() {
                Item::Vector { points, stroke, width, fill, outline } => Some((points.clone(), *stroke, *width, *fill, outline.clone())),
                Item::Shape { shape: crate::document::Shape::DashedLine | crate::document::Shape::DashedArrow, start, end, color: [r,g,b], width, .. } =>
                    Some((vec![*start,*end], [*r,*g,*b,255], *width, [0;4], VectorStyle { pen: 2, ..Default::default() })),
                Item::Shape { shape, start, end, color: [r, g, b], width, fill, hatch } =>
                    crate::render::shape_outline(*shape, *start, *end).map(|points| (
                        points, [*r, *g, *b, 255], *width, fill.map_or([0; 4], |[r, g, b]| [r, g, b, 255]), VectorStyle { hatch: *hatch, ..Default::default() },
                    )),
                Item::Panel { start, end, color: [r, g, b], activity: None, .. } =>
                    crate::render::shape_outline(crate::document::Shape::Rectangle, *start, *end)
                        .map(|points| (points, [0; 4], 0.0, [*r, *g, *b, 255], VectorStyle::default())),
                _ => None,
            };
            if let Some((mut points, stroke, width, fill, outline)) = vector {
                if let Item::Rotated { center, radians, .. } = item {
                    points.iter_mut().for_each(|point| *point = point.rotate(*center, *radians));
                }
                self.vector(&mut contents, &mut tree, &points, min, stroke, width, fill, order, &outline)?;
                continue;
            }
            match item.unrotated() {
                Item::Text { style: Some(style), .. } if style.equation => {
                    self.rendered_object(renderer, item, min, &mut contents, &mut tree, order)?;
                }
                Item::Text { position, text, color, size, style } if !text.is_empty() => {
                    let [w, h] = style.as_ref().map_or_else(
                        || [renderer.text_width(text, *size).max(*size) + 8.0, size * 1.3 * text.lines().count().max(1) as f32],
                        |style| [style.width, style.height],
                    );
                    let (origin, angle) = match item {
                        Item::Rotated { center, radians, .. } => (position.rotate(*center, *radians), *radians),
                        _ => (*position, 0.0),
                    };
                    self.text(&mut contents, &mut tree, text, origin - min, [w, h], angle, *size,
                        *color, style.as_ref(), order, renderer)?;
                }
                Item::Stroke { points, color, width, marker } => {
                    if let Item::Rotated { center, radians, .. } = item {
                        let points = points.iter().map(|point| point.rotate(*center, *radians)).collect::<Vec<_>>();
                        self.stroke(&mut contents, &mut tree, &points, min, *color, *width, *marker, order)?;
                    } else {
                        self.stroke(&mut contents, &mut tree, points, min, *color, *width, *marker, order)?;
                    }
                }
                Item::Raster { .. } | Item::Vector { .. } | Item::Collection { .. } | Item::Table { .. } => unreachable!(),
                Item::Shape { .. } | Item::Panel { .. } => {
                    self.rendered_object(renderer, item, min, &mut contents, &mut tree, order)?;
                }
                Item::Rotated { .. } => unreachable!(),
                Item::Text { .. } => {}
            }
        }
        let drawings = tree[drawings_start..].to_vec();
        tree.push(b'n');
        contents.entry(&format!("{page_node}.in"), &tree)?;
        Ok(WrittenPage { archive: contents, node: page_node, object: page_id, background: background_id, drawings })
    }

    fn rendered_object(&mut self, renderer: &Renderer, item: &Item, min: Point, contents: &mut Archive, tree: &mut Vec<u8>, order: f32) -> Result<(), String> {
        let (start, end) = item.bounds(|text, size| renderer.text_width(text, size));
        let span = end - start;
        let pixels = (WIDTH as f32 * (4000.0 / (span.x.max(span.y) + 1150.0)).min(1.0)) as u32;
        let (image, origin, size) = renderer.sprite(item, View::standard(pixels.max(1)));
        let resource = self.picture_resource(image.encode_png().map_err(|error| error.to_string())?)?;
        self.picture(contents, tree, resource, origin - min, size, 0.0, order)
    }

    fn original(&mut self, image: &Arc<str>) -> Result<u32, String> {
        if let Some(&id) = self.images.get(image) {
            if let Some(resource) = self.resources.get_mut(&id) { resource.references += 1; }
            return Ok(id);
        }
        let data = STANDARD.decode(image.as_bytes()).map_err(|error| error.to_string())?;
        let id = self.picture_resource(data)?;
        self.images.insert(image.clone(), id);
        Ok(id)
    }

    fn picture_resource(&mut self, data: Vec<u8>) -> Result<u32, String> {
        let image = decode_image(&data).map_err(|error| error.to_string())?;
        let (data, extension) = if data.starts_with(b"\x89PNG\r\n\x1a\n") { (data, "png") }
            else if data.starts_with(b"\xff\xd8") { (data, "jpg") }
            else { (image.encode_png().map_err(|error| error.to_string())?, "png") };
        let id = self.id();
        let name = format!("{id}.{extension}");
        let mut dimensions = 21_u16.to_le_bytes().to_vec();
        dimensions.extend(image.width().to_le_bytes());
        dimensions.extend(image.height().to_le_bytes());
        self.register_resource(id, 6, Some(name.clone()));
        self.archive.entry(&format!("{id}.ir"), &stream(10, id, None, &[
            (1, date()), (2, number(2, 2)), (3, string(&name)), (4, number(3, 32)),
            (5, dimensions), (6, number(3, 1)),
        ]))?;
        self.archive.entry(&name, &data)?;
        Ok(id)
    }

    fn picture(&mut self, contents: &mut Archive, tree: &mut Vec<u8>, resource: u32, at: Point, size: Point, angle: f32, order: f32) -> Result<(), String> {
        let mut properties = drawable("Image", at, [size.x, size.y.abs()], angle, size.y < 0.0, order);
        properties.extend([(38, number(3, resource)), (39, flag(false)), (40, qcolor([255; 3], 255)),
            (41, flag(false)), (42, number(2, 1)), (43, real(22, &[-1.0, -1.0])),
            (44, flag(false)), (45, number(12, 0)), (46, flag(false)), (47, number(2, 0)),
            (48, flag(false)), (49, null_string()), (50, number(2, 0)), (51, number(2, 1))]);
        self.item(contents, tree, 9, &properties)
    }

    fn text(&mut self, contents: &mut Archive, tree: &mut Vec<u8>, text: &str, at: Point, size: [f32; 2], angle: f32,
            font_size: f32, color: [u8; 3], style: Option<&ImportedTextStyle>, order: f32, renderer: &Renderer) -> Result<(), String> {
        let id = self.id();
        if let Some(layout) = style.and_then(|style| style.native_for(text, color)).filter(|layout| !layout.encoded_runs.is_empty()) {
            let runs = STANDARD.decode(layout.encoded_runs.as_bytes()).map_err(|error| error.to_string())?;
            self.archive.entry(&format!("{id}.ir"), &stream(12, id, None, &[
                (1, date()), (2, number(2, 0)), (3, string("")), (4, runs),
                (5, string(&layout.html)), (6, number(2, 2)), (7, string(&layout.html)),
                (8, number(2, 2)), (9, number(2, 0)), (10, number(2, 0)), (11, real(6, &[0.0])),
            ]))?;
            let sx = layout.x_units_per_width * size[0];
            let sy = layout.y_units_per_size * font_size;
            let [x,y,_,_] = layout.rect;
            let local = Point { x: x * sx, y: y * sy }.rotate(Point::default(), angle);
            let origin = at - local;
            let mut props = drawable("Texte", origin, size, angle, false, order);
            text_no_border(&mut props);
            for (field, bytes) in &mut props {
                if *field == 2 {
                    *bytes = nested(7, 15, &[(1, date()), (2, real(26, &[origin.x,origin.y])),
                        (3, real(6, &[angle])), (4, real(26, &[sx,sy])), (5, flag(false)), (6, flag(false))]);
                } else if *field == 7 {
                    *bytes = real(127, &layout.rect);
                }
            }
            props.extend([(38, number(3,id)), (39, number(2,0)), (41, number(2,0)), (42,flag(false)), (43,number(2,0)), (44,number(2,1))]);
            return self.item(contents, tree, 11, &props);
        }
        let family = style.map(|style| style.family.as_str()).filter(|name| !name.is_empty()).unwrap_or("Segoe UI");
        let base = crate::text_format::Format {
            family: family.into(), size: font_size, color,
            bold: style.is_some_and(|style| style.bold),
            italic: style.is_some_and(|style| style.italic),
            underline: style.is_some_and(|style| style.underline),
        };
        let rich = style.filter(|style| !style.spans.is_empty());
        let mut visual_runs = rich.map_or_else(Vec::new, |style| renderer.native_runs(text, font_size, color, style));
        if visual_runs.is_empty() {
            visual_runs.push(crate::document::NativeTextRun {
                text: text.into(), baseline: Point { x: 0.0, y: font_size }, advance: size[0], points: font_size * 0.75,
                family: family.into(), bold: base.bold, italic: base.italic, underline: base.underline, color,
            });
        }
        let mut runs = vec![127, 0, 10, 0];
        runs.extend((visual_runs.len() as u32).to_le_bytes());
        for (index, run) in visual_runs.iter().enumerate() {
            let at = run.baseline;
            let size_px = run.points * (96.0 / 72.0);
            let weight = if run.bold { 700 } else { 400 };
            let height = if rich.is_some() { size_px * 1.15 } else { size[1] };
            runs.extend(object(31, index as u32 + 2, None, &[
                (1, date()), (2, real(127, &[at.x, at.y - size_px, run.advance, height])),
                (3, real(26, &[at.x, at.y])), (5, qcolor(run.color, 255)), (6, string(&run.text)),
                (7, string(&run.family)), (8, real(6, &[run.points])), (9, number(2, weight)),
                (10, flag(run.italic)), (11, flag(run.underline)), (12, flag(false)), (13, vec![127, 0, 2, 0, 0, 0, 0, 0]),
                (14, number(2, 0)), (15, real(20, &[0.0, size_px, 0.0, 0.0])), (16, string("")), (17, flag(false)),
            ]));
        }
        let alignment = style.map_or("left", |style| style.alignment.html());
        let mut fragments = String::new();
        let mut offset = 0;
        for span in rich.into_iter().flat_map(|style| &style.spans) {
            if span.start < offset || !text.is_char_boundary(span.start) || !text.is_char_boundary(span.end) || span.end <= span.start { continue; }
            html_text_span(&mut fragments, &text[offset..span.start], &base);
            html_text_span(&mut fragments, &text[span.start..span.end], &span.format);
            offset = span.end;
        }
        html_text_span(&mut fragments, &text[offset..], &base);
        let family = xml(family);
        let html = format!("<html><head><meta name=\"qrichtext\" content=\"1\" /></head><body style=\"font-family:{family}\"><p align=\"{alignment}\">{fragments}</p></body></html>");
        self.register_resource(id, 9, None);
        self.archive.entry(&format!("{id}.ir"), &stream(12, id, None, &[
            (1, date()), (2, number(2, 0)), (3, string("")), (4, runs), (5, string(&html)),
            (6, number(2, 2)), (7, string(&html)), (8, number(2, 2)), (9, number(2, 0)),
            (10, number(2, 0)), (11, real(6, &[0.0])),
        ]))?;
        let mut properties = drawable("Texte", at, size, angle, false, order);
        text_no_border(&mut properties);
        properties.extend([(38, number(3, id)), (39, number(3, 0)), (41, number(2, 0)),
            (42, flag(false)), (43, number(2, 0)), (44, number(2, 1))]);
        self.item(contents, tree, 11, &properties)
    }

    fn stroke(&mut self, contents: &mut Archive, tree: &mut Vec<u8>, points: &[Point], min: Point,
              color: [u8; 3], width: f32, marker: bool, order: f32) -> Result<(), String> {
        if points.len() > 100_000 {
            return Err("Un tracé dépasse la taille maximale du format Flipchart.".into());
        }
        let id = self.id();
        let start = points[0];
        let count = points.len().max(2) as u32;
        let mut records = vec![127, 0, 1, 0];
        records.extend(count.to_le_bytes());
        records.extend((count * 16).to_le_bytes());
        for p in points.iter().copied().chain((points.len() == 1).then_some(start)) {
            records.extend(f64::from(p.x - start.x).to_le_bytes());
            records.extend(f64::from(p.y - start.y).to_le_bytes());
        }
        self.register_resource(id, 5, None);
        self.archive.entry(&format!("{id}.ir"), &stream(4, id, None,
            &[(1, date()), (2, number(2, 0)), (3, string("")), (4, records)]))?;
        let mut low = start;
        let mut high = start;
        for point in points {
            low.x = low.x.min(point.x);
            low.y = low.y.min(point.y);
            high.x = high.x.max(point.x);
            high.y = high.y.max(point.y);
        }
        let mut props = drawable("Tracé", start - min, [0.0, 0.0], 0.0, false, order);
        props.retain(|(field, _)| !matches!(field, 7 | 10));
        props.push((7, real(127, &[low.x - start.x - width * 0.5, low.y - start.y - width * 0.5,
            high.x - low.x + width, high.y - low.y + width])));
        props.extend([(10, ink(color, if marker { 82 } else { 255 }, width.round().max(1.0) as u32)),
            (38, number(2, if marker { 82 } else { 255 })), (39, number(3, id)), (42, flag(false)), (43, number(2, 0)),
            (44, flag(false)), (45, null_string()), (46, number(2, 0)), (47, number(2, 0)),
            (48, number(2, 0)), (49, number(2, 1))]);
        self.item(contents, tree, 3, &props)
    }

    fn vector(&mut self, contents: &mut Archive, tree: &mut Vec<u8>, points: &[Point], min: Point,
              stroke: [u8; 4], width: f32, fill: [u8; 4], order: f32, outline: &VectorStyle) -> Result<(), String> {
        let id = self.id();
        let mut start = points[0];
        let mut end = points[0];
        for point in &points[1..] {
            start.x = start.x.min(point.x);
            start.y = start.y.min(point.y);
            end.x = end.x.max(point.x);
            end.y = end.y.max(point.y);
        }
        let mut geometry = vec![127, 0, 2, 0];
        geometry.extend_from_slice(&((outline.breaks.len() + 1) as u32).to_le_bytes());
        for contour in outline.contours(points) {
            let count = contour.len() as u32;
            geometry.extend_from_slice(&count.to_le_bytes());
            geometry.extend_from_slice(&(count * 16).to_le_bytes());
            for point in contour {
                geometry.extend_from_slice(&f64::from(point.x - start.x).to_le_bytes());
                geometry.extend_from_slice(&f64::from(point.y - start.y).to_le_bytes());
            }
        }
        self.register_resource(id, 8, None);
        self.archive.entry(&format!("{id}.ir"), &stream(8, id, None,
            &[(1, date()), (2, number(2, 0)), (3, string("")), (4, geometry)]))?;
        let span = end - start;
        let [r, g, b, alpha] = stroke;
        let [fr, fg, fb, fa] = fill;
        let has_stroke = alpha > 0 && width > 0.0;
        let width = if has_stroke { width.round().max(1.0) } else { 0.0 };
        let mut props = drawable("Forme", start - min, [span.x, span.y], 0.0, false, order);
        props.retain(|(field, _)| !matches!(field, 7 | 10));
        props.extend([
            (7, real(127, &[-width * 0.5, -width * 0.5, span.x + width, span.y + width])),
            (10, nested(6, 20, &[
                (1, date()), (2, number(2, 0)), (3, number(3, width as u32)), (4, number(2, if has_stroke { outline.pen.max(1) } else { 0 })),
                (5, number(2, 32)), (6, number(2, 128)), (7, qcolor([r, g, b], alpha)),
                (8, number(2, if fa > 0 { outline.hatch.brush() } else { 0 })), (9, qcolor([fr, fg, fb], fa)), (10, number(2, 0)),
                (11, qcolor([0; 3], 255)), (13, qcolor([0; 3], 255)), (14, number(2, 0)),
            ])),
            (38, number(3, id)), (39, number(2, 1)), (47, number(2, 0)),
            (48, vec![127, 0, 16, 0, 0, 0, 0, 0]),
        ]);
        self.item(contents, tree, 7, &props)
    }

    fn item(&mut self, contents: &mut Archive, tree: &mut Vec<u8>, kind: u16, properties: &[(u16, Vec<u8>)]) -> Result<(), String> {
        let id = self.id();
        let tag = self.id();
        node(tree, tag, kind, id);
        tree.push(b'n');
        contents.entry(&format!("{id}.io"), &stream(kind, id, Some(tag), properties))
    }
}

fn drawable(name: &str, at: Point, [w, h]: [f32; 2], angle: f32, flip_y: bool, order: f32) -> Vec<(u16, Vec<u8>)> {
    let transform = nested(7, 15, &[
        (1, date()), (2, real(26, &[at.x, at.y])), (3, real(6, &[angle])), (4, real(26, &[1.0, 1.0])),
        (5, flag(false)), (6, flag(flip_y)),
    ]);
    let correction = nested(8, 21, &[(1, date()), (2, real(26, &[0.0, 0.0]))]);
    vec![
        (1, date()), (2, transform), (3, real(26, &[0.0, 0.0])), (4, string(name)), (5, string_list_empty()),
        (6, flag(true)), (7, real(127, &[0.0, 0.0, w, h])), (8, number(2, 1)), (9, real(6, &[order])),
        (10, ink([0; 3], 255, 0)), (11, correction.clone()), (12, correction),
        (13, number(2, 1)), (14, number(2, 1)), (15, number(2, 1)), (16, flag(false)), (17, flag(true)),
        (18, flag(false)), (19, flag(false)), (20, reference(0, 0, 0)), (21, reference(0, 0, 0)),
        (22, real(26, &[0.0, 0.0])), (23, number(2, 0)), (24, number(2, 0)), (25, reference(0, 0, 0)),
        (26, real(26, &[0.0, 0.0])), (27, number(2, 10)), (28, number(2, 0)), (29, reference(0, 0, 0)),
        (30, string_list_empty()), (31, number(2, 1)), (32, number(2, 0)), (33, number(9, 0)),
        (35, number(2, 0)), (36, number(2, 0)), (37, flag(true)),
    ]
}

fn text_no_border(properties: &mut [(u16, Vec<u8>)]) {
    if let Some((_, style)) = properties.iter_mut().find(|(field, _)| *field == 10) {
        *style = nested(6, 20, &[
            (1, date()), (2, number(2, 0)), (3, number(3, 0)), (4, number(2, 0)),
            (5, number(2, 32)), (6, number(2, 128)), (7, qcolor([0; 3], 255)),
            (8, number(2, 0)), (9, qcolor([0; 3], 255)), (10, number(2, 0)),
            (11, qcolor([0; 3], 255)), (13, qcolor([0; 3], 255)), (14, number(2, 0)),
        ]);
    }
}

fn ink(color: [u8; 3], alpha: u8, width: u32) -> Vec<u8> {
    nested(6, 20, &[
        (1, date()), (2, number(2, 0)), (3, number(3, width)), (4, number(2, 1)),
        (5, number(2, 32)), (6, number(2, 128)), (7, qcolor(color, alpha)),
        (8, number(2, 0)), (9, qcolor(color, alpha)), (10, number(2, 0)),
        (11, qcolor([0; 3], 255)), (13, qcolor([0; 3], 255)), (14, number(2, 0)),
    ])
}

struct Archive {
    data: Vec<u8>,
    entries: usize,
}

impl Archive {
    fn new() -> Self {
        let mut data = BAMBOO.to_vec();
        data.extend([7, 0]);
        wide(&mut data, "1.0");
        wide(&mut data, "");
        data.extend([0, 0, 1, 0]);
        Self { data, entries: 0 }
    }

    fn entry(&mut self, name: &str, bytes: &[u8]) -> Result<(), String> {
        let limit = if name == EDITABLE_COPY { EDITABLE_LIMIT + 8 } else if name == ORIGINAL_COPY { ARCHIVE_LIMIT } else { ENTRY_LIMIT };
        if bytes.len() > limit || self.entries >= MAX_ENTRIES || self.data.len() + bytes.len() > ARCHIVE_LIMIT {
            return Err(format!("Le Flipchart contient une ressource trop grande ou trop de ressources ({name})."));
        }
        wide(&mut self.data, name);
        for _ in 0..3 {
            wide(&mut self.data, CREATED);
        }
        self.entries += 1;
        self.data.extend((bytes.len() as u64).to_le_bytes());
        let mut compressed = Vec::new();
        if name != ORIGINAL_COPY && !name.ends_with(".png") && !name.ends_with(".thm") {
            let mut encoder = ZlibEncoder::new(Vec::new(), Compression::fast());
            encoder.write_all(bytes).map_err(|error| error.to_string())?;
            compressed = encoder.finish().map_err(|error| error.to_string())?;
        }
        if !compressed.is_empty() && compressed.len() + 12 < bytes.len() {
            self.data.push(1);
            self.data.extend(((compressed.len() + 4) as u64).to_le_bytes());
            self.data.extend((bytes.len() as u32).to_be_bytes());
            self.data.extend(compressed);
        } else {
            self.data.push(0);
            self.data.extend(bytes);
        }
        Ok(())
    }
}

fn header(signature: &[u8]) -> Vec<u8> {
    let mut value = signature.to_vec();
    value.extend([1, 0, 7, 0]);
    value
}

fn node(out: &mut Vec<u8>, id: u32, kind: u16, instance: u32) {
    out.push(b'N');
    out.extend(id.to_le_bytes());
    out.extend(kind.to_le_bytes());
    out.extend(instance.to_le_bytes());
}

fn stream(kind: u16, id: u32, link: Option<u32>, fields: &[(u16, Vec<u8>)]) -> Vec<u8> {
    let mut out = header(BAMBOO);
    out.extend(object(kind, id, link, fields));
    out
}

fn object(kind: u16, id: u32, link: Option<u32>, fields: &[(u16, Vec<u8>)]) -> Vec<u8> {
    let mut out = vec![b'O'];
    out.extend(kind.to_le_bytes());
    out.extend(id.to_le_bytes());
    out.push(b'M');
    out.extend((fields.len() as u32).to_le_bytes());
    for (_, value) in fields {
        out.extend(((value.len() + 4) as u32).to_le_bytes());
    }
    out.push(b'm');
    for (field, value) in fields {
        out.push(b'P');
        out.extend(field.to_le_bytes());
        out.extend(value);
        out.push(b'p');
    }
    if let Some(link) = link {
        out.push(b'R');
        out.extend(link.to_le_bytes());
        out.push(b'r');
    }
    out.push(b'o');
    out
}

fn nested(subtype: u16, kind: u16, fields: &[(u16, Vec<u8>)]) -> Vec<u8> {
    let mut value = 127_u16.to_le_bytes().to_vec();
    value.extend(subtype.to_le_bytes());
    value.extend(object(kind, 2, None, fields));
    value
}

fn wide(out: &mut Vec<u8>, text: &str) {
    out.extend((text.encode_utf16().count() as u32 * 2).to_le_bytes());
    for unit in text.encode_utf16() {
        out.extend(unit.to_le_bytes());
    }
}

fn string(text: &str) -> Vec<u8> {
    let mut out = vec![10, 0, 1, 0];
    wide(&mut out, text);
    out
}

fn string_list_empty() -> Vec<u8> { vec![11, 0, 1, 0, 0, 0, 0, 0] }

fn null_string() -> Vec<u8> { vec![10, 0, 1, 0, 255, 255, 255, 255] }
fn date() -> Vec<u8> { vec![16, 0, 234, 7, 1, 1, 0, 0, 0] }
fn flag(value: bool) -> Vec<u8> { vec![1, 0, if value { 255 } else { 0 }] }

fn qcolor([r, g, b]: [u8; 3], alpha: u8) -> Vec<u8> { vec![67, 0, r, g, b, alpha] }

fn number(kind: u16, value: u32) -> Vec<u8> {
    let mut out = kind.to_le_bytes().to_vec();
    out.extend(value.to_le_bytes());
    out
}

fn real(kind: u16, values: &[f32]) -> Vec<u8> {
    let mut out = kind.to_le_bytes().to_vec();
    if kind == 127 {
        out.extend([5, 0]);
    }
    for &value in values {
        out.extend(f64::from(value).to_le_bytes());
    }
    out
}

fn reference(kind: u16, object: u32, tag: u32) -> Vec<u8> {
    let mut out = vec![127, 0, 9, 0];
    out.extend(tag.to_le_bytes());
    out.extend(object.to_le_bytes());
    out.extend(kind.to_le_bytes());
    out
}

fn html_text_span(out: &mut String, text: &str, format: &crate::text_format::Format) {
    use std::fmt::Write as _;
    if text.is_empty() { return; }
    let family = xml(&format.family);
    let points = format.size * 0.75;
    let [r, g, b] = format.color;
    let weight = if format.bold { 700 } else { 400 };
    let italic = if format.italic { "italic" } else { "normal" };
    let underline = if format.underline { "underline" } else { "none" };
    let text = xml(text).replace('\n', "<br />");
    let _ = write!(out, "<span style=\"font-family:{family};font-size:{points}pt;font-weight:{weight};font-style:{italic};text-decoration:{underline};color:#{r:02x}{g:02x}{b:02x}\">{text}</span>");
}

fn xml(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn fingerprint(data: &[u8]) -> u64 {
    data.iter().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x100_0000_01b3)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::Shape;

    #[test]
    fn flipchart_contains_native_objects_and_an_exact_editable_copy() {
        let renderer = Renderer::new();
        let mut document = Document::empty();
        document.title = "Énergie & géométrie".into();
        let mut sample = tiny_skia::Pixmap::new(32, 24).unwrap();
        sample.fill(tiny_skia::Color::from_rgba8(13, 69, 196, 255));
        let png: Arc<str> = STANDARD.encode(sample.encode_png().unwrap()).into();
        let page = &mut document.pages[0];
        page.items = vec![
            Item::Raster { start: Point { x: 45.0, y: 62.0 }, end: Point { x: 205.0, y: 182.0 }, image: png.clone(), placement: None },
            Item::Text { position: Point { x: 245.0, y: 100.0 }, text: "Énergie & géométrie\nPage 1".into(), color: [197, 15, 42], size: 31.0, style: None },
            Item::Stroke { points: vec![Point { x: 210.0, y: 260.0 }, Point { x: 510.0, y: 300.0 }],
                color: [12, 21, 204], width: 8.0, marker: true },
            Item::Shape { shape: Shape::Compass, start: Point { x: 600.0, y: 430.0 }, end: Point { x: 755.0, y: 430.0 },
                color: [58, 76, 80], width: 3.0, fill: None, hatch: Default::default() },
            Item::Vector {
                points: vec![Point { x: 900.0, y: 200.0 }, Point { x: 995.0, y: 230.0 },
                    Point { x: 900.0, y: 270.0 }, Point { x: 900.0, y: 200.0 }],
                width: 4.0, stroke: [162, 0, 255, 255], fill: [255, 255, 0, 255], outline: Default::default(),
            },
            Item::Shape { shape: Shape::RoundedRectangle, start: Point { x: 800.0, y: 440.0 },
                end: Point { x: 980.0, y: 535.0 }, color: [20, 33, 75], width: 4.0, fill: Some([220, 236, 244]), hatch: crate::document::Hatch::Diagonal },
            Item::Shape { shape: Shape::DashedArrow, start: Point { x: 100.0, y: 600.0 }, end: Point { x: 300.0, y: 610.0 },
                color: [20, 33, 75], width: 4.0, fill: None, hatch: Default::default() },
        ].into();
        page.items_mut()[0].rotate_by(Point { x: 125.0, y: 122.0 }, 0.5);
        if let Item::Text { style, .. } = &mut page.items_mut()[1] {
            *style = Some(ImportedTextStyle { width: 470.0, height: 75.0, bold: true, family: "Noto Sans".into(),
                italic: true, underline: true, alignment: crate::document::TextAlignment::Center, equation: false,
                spans: vec![crate::text_format::Span {
                    start: "Énergie & ".len(), end: "Énergie & géométrie".len(),
                    format: crate::text_format::Format { family: "Times New Roman".into(), size: 33.0,
                        color: [10, 80, 194], bold: false, italic: true, underline: false },
                }], native_layout: None });
        }
        page.items_mut()[1].rotate_by(Point { x: 245.0, y: 100.0 }, 0.3);
        document.pages.push(Page::new(Background::Grid));
        let bytes = write(&document, &renderer).unwrap();
        assert_eq!(open_saved(&bytes).unwrap(), Some(document.clone()));

        let entries = bamboo_entries(&bytes).unwrap();
        let editable = entries.get(EDITABLE_COPY).unwrap();
        let native_bytes = &bytes[..editable.record_start];
        let native = crate::flipchart::open(native_bytes, document.title.clone()).unwrap();
        assert_eq!(native.pages.len(), 2);
        assert!(!native.import_warning);
        assert!(matches!(&native.pages[0].items[0], Item::Raster { image, placement: Some(placement), .. }
            if image == &png && (placement.across.y.atan2(placement.across.x) - 0.5).abs() < 0.001));
        assert!(matches!(&native.pages[0].items[1], Item::Rotated { radians, .. } if (*radians - 0.3).abs() < 0.001));
        assert!(matches!(native.pages[0].items[1].unrotated(), Item::Text { text, color, style: Some(style), .. }
            if text == "Énergie & géométrie\nPage 1" && *color == [197, 15, 42]
                && style.family == "Noto Sans" && style.bold && style.italic && style.underline
                && style.alignment == crate::document::TextAlignment::Center
                && style.native_layout.as_ref().is_some_and(|native| native.runs.iter().any(|run|
                    run.color == [10, 80, 194] && run.family == "Times New Roman" && run.text == "géométrie"))));
        assert!(matches!(&native.pages[0].items[2], Item::Stroke { color, marker: true, width, .. }
            if *color == [12, 21, 204] && (*width - 8.0).abs() < 0.01));
        assert!(matches!(&native.pages[0].items[3], Item::Raster { .. }));
        assert_eq!(native.pages[0].items[4], document.pages[0].items[4]);
        assert!(matches!(&native.pages[0].items[5], Item::Vector { points, fill: [220, 236, 244, 255], outline, .. }
            if points.len() > 40 && points.first() == points.last() && outline.hatch == crate::document::Hatch::Diagonal));
        assert!(matches!(&native.pages[0].items[6], Item::Vector { points, outline, .. }
            if points.len() == 3 && outline.pen == 1));
        assert!(matches!(&native.pages[0].items[7], Item::Vector { points, outline, .. }
            if points.len() == 2 && outline.pen == 2));
        assert!(matches!(&native.pages[1].items[0], Item::Raster { .. }));

        let mut edited = document.clone();
        edited.pages[0].items_mut().remove(0);
        let edited = write(&edited, &renderer).unwrap();
        let index = bamboo_entries(&edited).unwrap()[EDITABLE_COPY].record_start;
        let mut stale = edited[..index].to_vec();
        stale.extend_from_slice(&bytes[editable.record_start..]);
        assert_eq!(open_saved(&stale).unwrap(), None, "la copie TBI-Wan périmée ne masque pas les modifications natives");
        assert_eq!(crate::flipchart::open(&stale, document.title).unwrap().pages[0].items.len(), 7);

        if let Some(directory) = std::env::var_os("TBIWAN_UI_TEST_OUTPUT") {
            std::fs::write(std::path::PathBuf::from(directory).join("export-test.flipchart"), bytes).unwrap();
        }
    }
}
