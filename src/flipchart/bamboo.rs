use super::{BAMBOO, BambooEntry, Input, NODE_TREE, Report, bamboo_data, bamboo_entries, rich_text, u16_at, u32_at};
use crate::{
    document::{Background, HEIGHT, Item, Page, Point, RasterPlacement, WIDTH},
    render::decode_image,
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use std::{collections::{BTreeMap, HashMap, VecDeque}, sync::Arc};

const OBJECT_PAGE: u16 = 2;
const OBJECT_ANNOTATION: u16 = 3;
const OBJECT_ANNOTATION_RESOURCE: u16 = 4;
const OBJECT_SHAPE: u16 = 7;
const OBJECT_SHAPE_RESOURCE: u16 = 8;
const OBJECT_IMAGE: u16 = 9;
const OBJECT_IMAGE_RESOURCE: u16 = 10;
const OBJECT_TEXT: u16 = 11;
const OBJECT_TEXT_RESOURCE: u16 = 12;
const OBJECT_GRID: u16 = 13;
const OBJECT_GRID_STYLE: u16 = 14;
const OBJECT_TRANSFORM: u16 = 15;
const OBJECT_GROUP: u16 = 18;
const OBJECT_INK: u16 = 20;
const OBJECT_BACKGROUND: u16 = 29;

pub(super) fn overlay_order(data: &[u8], id: u32) -> Option<([f32; 2], i32, f32)> {
    let entries = bamboo_entries(data)?;
    let records = entries.iter().filter(|(name, _)| name.ends_with(".io") || name.ends_with(".ic"));
    let mut dimensions = None;
    let mut top = (1, 0.0_f32);
    for (_, entry) in records {
        let bytes = bamboo_data(data, entry)?;
        for object in read_objects(&bytes)? {
            if object.kind == OBJECT_PAGE && object.id == id {
                dimensions = object.coordinates::<2>(6, 2).filter(|[w, h]| *w > 0.0 && *h > 0.0)
                    .or_else(|| object.coordinates::<2>(7, 2));
            } else if let Some(layer) = object.number(8).map(|layer| layer as i32)
                && let Some(z) = object.float(9)
                && (layer > top.0 || (layer == top.0 && z > top.1)) {
                top = (layer, z);
            }
        }
    }
    let dimensions = dimensions?;
    (top.0 <= 3 && top.1 < 500_000.0 && dimensions.iter().all(|size| *size > 0.0)).then_some((dimensions, top.0, top.1))
}

pub(super) struct Originals<'a> {
    data: &'a [u8],
    entries: &'a BTreeMap<String, BambooEntry>,
    image_files: HashMap<u32, String>,
    media_files: HashMap<u32, String>,
    images: HashMap<String, Option<Picture>>,
    image_bytes: usize,
}

#[derive(Clone)]
struct Picture {
    data: Arc<str>,
    white_bitmap: bool,
}

impl<'a> Originals<'a> {
    pub(super) fn new(data: &'a [u8], entries: &'a BTreeMap<String, BambooEntry>) -> Self {
        let (image_files, media_files) = entries.iter().filter(|(name, _)| name.ends_with(".io"))
            .find_map(|(_, entry)| image_catalog(&bamboo_data(data, entry)?)).unwrap_or_default();
        Self { data, entries, image_files, media_files, images: HashMap::new(), image_bytes: 0 }
    }

    fn file(&self, name: &str) -> Option<Vec<u8>> {
        bamboo_data(self.data, self.entries.get(name)?)
    }

    fn picture(&mut self, id: u32) -> Option<Picture> {
        let catalog_name = self.image_files.get(&id).filter(|name| self.entries.contains_key(*name));
        let key = catalog_name.cloned().unwrap_or_else(|| format!("@{id}"));
        if let Some(image) = self.images.get(&key) {
            return image.clone();
        }
        let bytes = catalog_name.and_then(|name| self.file(name)).and_then(normalized_image)
            .or_else(|| ["png", "jpg", "jpeg", "bmp"]
            .into_iter()
            .filter_map(|extension| self.file(&format!("{id}.{extension}")))
            .find_map(normalized_image))
            .or_else(|| {
                let resource_data = self.file(&format!("{id}.ir"))?;
                let resource = read_objects(&resource_data)?.into_iter()
                    .find(|object| object.kind == OBJECT_IMAGE_RESOURCE)?;
                let filename = qstring(resource.prop(3)?)?;
                let entry = filename.rsplit(['/', '\\']).next()?.to_ascii_lowercase();
                normalized_image(self.file(&entry)?)
            });
        let image = bytes.and_then(|(bytes, white_bitmap)| {
            if self.image_bytes + bytes.len() > 42 * 1024 * 1024 {
                return None;
            }
            self.image_bytes += bytes.len();
            Some(Picture { data: Arc::from(STANDARD.encode(bytes)), white_bitmap })
        });
        self.images.insert(key, image.clone());
        image
    }

    fn missing_bitmap(&self, id: u32) -> bool {
        if ["bmp", "png", "jpg", "jpeg"].iter().any(|extension| self.entries.contains_key(&format!("{id}.{extension}"))) {
            return false;
        }
        let Some(data) = self.file(&format!("{id}.ir")) else { return false };
        let Some(filename) = read_objects(&data).and_then(|objects| {
            let resource = objects.into_iter().find(|object| object.kind == OBJECT_IMAGE_RESOURCE)?;
            qstring(resource.prop(3)?)
        }) else { return false };
        let entry = filename.rsplit(['/', '\\']).next().unwrap_or(&filename).to_ascii_lowercase();
        entry.ends_with(".bmp") && !self.entries.contains_key(&entry)
    }

    pub(super) fn page(&mut self, id: u32, report: &mut Report) -> Option<Page> {
        let data = self.file(&format!("{id}.fpg"))?;
        let entries = bamboo_entries(&data)?;
        let node_data = entries.iter().filter(|(name, _)| name.ends_with(".in"))
            .find_map(|(_, entry)| bamboo_data(&data, entry))?;
        let (root, nodes) = read_nodes(&node_data)?;
        if root.kind != OBJECT_PAGE {
            return None;
        }
        let files: Vec<_> = [".ic", ".io"].into_iter().flat_map(|suffix| {
            entries.iter().filter(move |(name, _)| name.ends_with(suffix))
        }).filter_map(|(_, entry)| bamboo_data(&data, entry)).collect();
        let mut objects = HashMap::<u32, Object<'_>>::new();
        for bytes in &files {
            for object in read_objects(bytes).unwrap_or_default() {
                objects.entry(object.id).and_modify(|previous| {
                    previous.props.extend(object.props.iter().map(|(&key, &value)| (key, value)));
                }).or_insert(object);
            }
        }

        let metadata = objects.get(&root.object)?;
        let dimensions = metadata.coordinates::<2>(6, 2)
            .filter(|[w, h]| *w > 0.0 && *h > 0.0)
            .or_else(|| metadata.coordinates::<2>(7, 2))?;
        let space = PageSpace::new(dimensions)?;
        let mut page = Page::new(Background::White);
        page.source_extent = Some(space.viewport()?);
        let mut layers = Vec::new();
        let mut skipped = 0;
        let mut decorations = 0;
        let mut images = Vec::new();
        let mut text_positions = HashMap::new();
        let mut white_backdrop = false;
        let parents = nodes.iter().map(|node| node.group).collect::<Vec<_>>();
        for (order, node) in nodes.into_iter().enumerate() {
            if node.kind == OBJECT_GROUP {
                report.groups += 1;
                continue;
            }
            if matches!(node.kind, OBJECT_GRID | OBJECT_GRID_STYLE) {
                continue;
            }
            let Some(object) = objects.get(&node.object) else {
                skipped += 1;
                continue;
            };
            if node.kind == OBJECT_BACKGROUND {
                if let Some(item) = self.background(object, &space) {
                    page.items_mut().push(item);
                    decorations += 1;
                }
                continue;
            }
            if object.prop(6).and_then(|value| value.get(2)) == Some(&0) {
                continue;
            }
            if object.kind == OBJECT_IMAGE {
                images.push((order, object));
                continue;
            }
            if let Some(item) = self.drawable(object, &space) {
                let layer = object.number(8).map_or(1, |layer| layer as i32);
                let z = object.float(9).unwrap_or(0.0);
                if matches!(item.unrotated(), Item::Text { .. })
                    && let (Some(transform), Some([_, _, width, _])) = (Transformation::for_object(object), object.coordinates(7, 4))
                {
                    text_positions.insert((layer, z.to_bits(), transform.dx.to_bits(), transform.dy.to_bits()), width);
                }
                if let Item::Vector { points, fill: [255, 255, 255, 255], .. } = &item {
                    let [start, end] = space.viewport()?;
                    let corners = [start, end, Point { x: start.x, y: end.y }, Point { x: end.x, y: start.y }];
                    white_backdrop |= points.len() == 5 && corners.iter().all(|corner| {
                        points.iter().any(|point| point.distance(*corner) < 1.0)
                    });
                }
                layers.push((layer, z, order, item, false));
            } else if self.empty_shape(object) {
                report.empty_shapes += 1;
            } else if !self.empty_text(object) {
                skipped += 1;
            }
        }
        let mut missing_images = Vec::new();
        let mut original_images = 0;
        for (order, object) in images {
            let Some(transform) = Transformation::for_object(object) else { skipped += 1; continue };
            let Some(rect) = object.coordinates::<4>(7, 4) else { skipped += 1; continue };
            let layer = object.number(8).map_or(1, |layer| layer as i32);
            let z = object.float(9).unwrap_or(0.0);
            let text_plate = text_positions.get(&(layer, (z + 1.0).to_bits(), transform.dx.to_bits(), transform.dy.to_bits()))
                .is_some_and(|width| (width - rect[2]).abs() <= 1.0);
            let covered_backdrop = layer < 0 && white_backdrop && transform.dx.abs() < 1.0 && transform.dy.abs() < 1.0
                && (rect[2] - space.width).abs() < 1.0 && (rect[3] - space.height).abs() < 1.0;
            let id = object.number(38);
            let picture = id.and_then(|id| self.picture(id));
            // Text backing plates can be stored once or omitted altogether. The independently
            // stored editable text and opaque page background reproduce these layers.
            if (text_plate || covered_backdrop) && picture.as_ref().map_or_else(
                || id.is_some_and(|id| self.missing_bitmap(id)), |image| image.white_bitmap,
            ) {
                report.backing_plates += 1;
            } else if let Some(item) = picture.and_then(|image| placed_picture(image.data, rect, &transform, &space)) {
                layers.push((layer, z, order, item, false));
                original_images += 1;
            } else {
                skipped += 1;
                if id.is_some_and(|id| !self.has_picture_payload(id)) {
                    missing_images.push((layer, z, order, rect, transform));
                }
            }
        }
        // If a damaged archive only supplies the lesson as a thumbnail, keep
        // the annotations as native objects and restore the missing regions
        // behind them from the thumbnail at their original page coordinates.
        if original_images == 0 && !layers.is_empty() && !missing_images.is_empty()
            && let Some(bytes) = self.file(&format!("{id}.thm"))
            && let Ok(thumbnail) = decode_image(&bytes)
        {
            for (layer, z, order, rect, transform) in missing_images {
                if let Some(item) = thumbnail_picture(&thumbnail, rect, &transform, &space) {
                    layers.push((layer, z, order, item, true));
                    report.preview_assets += 1;
                }
            }
        }
        layers.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)).then_with(|| a.2.cmp(&b.2)));
        let mut grouped = Vec::with_capacity(layers.len());
        for (_, _, order, item, from_thumbnail) in layers {
            match item.unrotated() {
                Item::Text { .. } => report.text += 1,
                Item::Raster { placement: Some(p), .. } if p.video_mp4.is_some() => report.videos += 1,
                Item::Raster { .. } if !from_thumbnail => report.images += 1,
                Item::Stroke { .. } => report.annotations += 1,
                Item::Vector { .. } => report.shapes += 1,
                _ => {}
            }
            grouped.push((order, item));
        }
        page.items_mut().extend(grouped_layers(grouped, &parents, report));
        report.skipped += skipped;
        if skipped > 0 && page.items.len() == decorations {
            return None;
        }
        report.editable += 1;
        Some(page)
    }

    fn has_picture_payload(&self, id: u32) -> bool {
        self.image_files.get(&id).is_some_and(|name| self.entries.contains_key(name))
            || ["bmp", "png", "jpg", "jpeg"].iter().any(|extension| {
                self.entries.contains_key(&format!("{id}.{extension}"))
            })
    }

    fn drawable(&mut self, object: &Object<'_>, space: &PageSpace) -> Option<Item> {
        let transform = Transformation::for_object(object)?;
        match object.kind {
            253 => {
                let poster = self.picture(object.number(38)?)?;
                let id = object.number(45)?;
                let direct = format!("{id}.mp4");
                let bytes = self.file(self.media_files.get(&id).unwrap_or(&direct))?;
                if bytes.get(4..8)? != b"ftyp" { return None; }
                let mut item = placed_picture(poster.data, object.coordinates(7, 4)?, &transform, space)?;
                if let Item::Raster { placement: Some(placement), .. } = &mut item {
                    placement.video_mp4 = Some(STANDARD.encode(bytes).into());
                }
                Some(item)
            }
            OBJECT_SHAPE => {
                let id = object.number(38)?;
                let data = self.file(&format!("{id}.ir"))?;
                let resource = read_objects(&data)?.into_iter().find(|item| item.kind == OBJECT_SHAPE_RESOURCE)?;
                let geometry = resource.prop(4)?;
                let mut stream = Input { data: geometry, at: 0 };
                if stream.take(4)? != [0x7f, 0, 2, 0] { return None; }
                let contours = stream.u32()? as usize;
                if !(1..=4096).contains(&contours) { return None; }
                let mut points = Vec::new();
                let mut breaks = Vec::new();
                for i in 0..contours {
                    let count = stream.u32()? as usize;
                    let length = stream.u32()? as usize;
                    if count < 2 || count > 100_000 - points.len() || length != count * 16 { return None; }
                    if i != 0 { breaks.push(points.len()); }
                    for record in stream.take(length)?.chunks_exact(16) {
                        let [x,y] = coordinates(record, 0)?;
                        points.push(space.point(transform.point(x, y))?);
                    }
                }
                if stream.at != geometry.len() { return None; }
                let ink = embedded(object.prop(10)?, OBJECT_INK)?;
                let [r, g, b] = qcolor(ink.prop(7)?)?;
                let stroke = [r, g, b, if ink.number(4) == Some(0) { 0 } else { *ink.prop(7)?.get(5)? }];
                let fill = ink.prop(9).filter(|_| ink.number(8) != Some(0)).and_then(|bytes| {
                    let [r, g, b] = qcolor(bytes)?;
                    Some([r, g, b, *bytes.get(5)?])
                }).unwrap_or([0; 4]);
                let width = ink.number(3).unwrap_or(0).max(u32::from(stroke[3] != 0)) as f32 * transform.sx.abs() * space.scale;
                let outline = crate::document::VectorStyle {
                    breaks, pen: ink.number(4).unwrap_or(1), hatch: crate::document::Hatch::from_brush(ink.number(8).unwrap_or(1)),
                };
                Some(Item::Vector { points, stroke, outline, width: width.clamp(0.0, 250.0), fill })
            }
            OBJECT_TEXT => {
                let resource_id = object.number(38)?;
                let data = self.file(&format!("{resource_id}.ir"))?;
                let resource = read_objects(&data)?.into_iter().find(|item| item.kind == OBJECT_TEXT_RESOURCE)?;
                let (html, rich) = [5, 7].into_iter().find_map(|field| {
                    let html = qstring(resource.prop(field)?)?;
                    Some((html.clone(), rich_text(&html)?))
                })?;
                let [x, y, w, h] = object.coordinates(7, 4)?;
                let position = space.point(transform.point(x, y))?;
                let size = (rich.points * (96.0 / 72.0) * transform.sy.abs() * space.scale).clamp(2.0, 200.0);
                let mut style = rich.style(
                    (w * transform.sx.abs() * space.scale).max(size).min(10_000.0),
                    (h * transform.sy.abs() * space.scale).max(size).min(10_000.0),
                );
                if let Some(raw) = resource.prop(4)
                    && let Some(runs) = text_runs(raw, &rich.content)
                    && transform.sx > 0.0 && transform.sy > 0.0
                {
                    style.native_layout = Some(Arc::new(crate::document::NativeTextLayout {
                        source_text: rich.content.clone(), source_color: rich.color,
                        rect: [x,y,w,h], x_units_per_width: transform.sx * space.scale / style.width,
                        y_units_per_size: transform.sy * space.scale / size,
                        runs, encoded_runs: STANDARD.encode(raw).into(), html: html.into(),
                    }));
                }
                let mut item = Item::Text { position, text: rich.content, color: rich.color, size, style: Some(style) };
                let angle = transform.sin.atan2(transform.cos);
                if angle.abs() > 0.0001 {
                    item.rotate_by(position, angle);
                }
                Some(item)
            }
            OBJECT_ANNOTATION => {
                let resource_id = object.number(39)?;
                let data = self.file(&format!("{resource_id}.ir"))?;
                let resource = read_objects(&data)?.into_iter().find(|item| item.kind == OBJECT_ANNOTATION_RESOURCE)?;
                let mut stream = Input { data: resource.prop(4)?, at: 4 };
                let count = stream.u32()? as usize;
                let length = stream.u32()? as usize;
                if count == 0 || count > 100_000 || length != count * 16 {
                    return None;
                }
                let mut points = Vec::with_capacity(count);
                for record in stream.take(length)?.chunks_exact(16) {
                    let [x, y] = coordinates(record, 0)?;
                    points.push(space.point(transform.point(x, y))?);
                }
                let ink = object.prop(10).and_then(|ink| embedded(ink, OBJECT_INK));
                let width = ink.as_ref().and_then(|ink| ink.number(3)).unwrap_or(3) as f32;
                let color = ink.as_ref().and_then(|ink| ink.prop(7)).and_then(qcolor).unwrap_or([35, 40, 37]);
                let marker = ink.as_ref().and_then(|ink| ink.prop(7)).and_then(|color| color.get(5))
                    .is_some_and(|&alpha| alpha < 220);
                Some(Item::Stroke {
                    points, color,
                    width: (width * transform.sx.abs() * space.scale).clamp(1.0, 250.0),
                    marker,
                })
            }
            _ => None,
        }
    }

    fn empty_shape(&self, object: &Object<'_>) -> bool {
        if object.kind != OBJECT_SHAPE || object.coordinates::<4>(7, 4)
            .is_none_or(|[_, _, w, h]| w != 0.0 || h != 0.0) { return false; }
        object.number(38).and_then(|id| self.file(&format!("{id}.ir"))).is_some_and(|bytes| {
            read_objects(&bytes).is_some_and(|objects| objects.iter().any(|resource|
                resource.kind == OBJECT_SHAPE_RESOURCE && resource.prop(4) == Some(&[
                    127, 0, 2, 0, 1, 0, 0, 0, 0, 0, 0, 0, 255, 255, 255, 255
                ])))
        })
    }

    fn empty_text(&self, object: &Object<'_>) -> bool {
        if object.kind != OBJECT_TEXT
            || object.coordinates::<4>(7, 4).is_none_or(|[_, _, w, h]| w > 0.0 && h > 0.0)
        {
            return false;
        }
        object.number(38)
            .and_then(|id| self.file(&format!("{id}.ir")))
            .is_some_and(|data| {
                read_objects(&data).is_some_and(|objects| objects.iter().any(|resource| {
                    resource.kind == OBJECT_TEXT_RESOURCE
                        && resource.prop(4).and_then(|runs| u32_at(runs, 4)) == Some(0)
                }))
            })
    }

    fn background(&mut self, object: &Object<'_>, space: &PageSpace) -> Option<Item> {
        if let Some(background) = object.prop(4).and_then(|bytes| embedded(bytes, OBJECT_IMAGE)) {
            let transform = Transformation::for_object(&background)?;
            let rect = background.coordinates(7, 4)?;
            let image = self.picture(background.number(38)?)?;
            return placed_picture(image.data, rect, &transform, space);
        }
        let color = object.prop(3).and_then(|ink| embedded(ink, OBJECT_INK))
            .and_then(|ink| qcolor(ink.prop(9)?))?;
        let [start, end] = space.viewport()?;
        (color != [255, 255, 255]).then_some(Item::Panel { start, end, color, activity: None, appearance: None })
    }
}

// The document indexes logical picture IDs separately from the physical archive entries.
fn text_runs(data: &[u8], text: &str) -> Option<Vec<crate::document::NativeTextRun>> {
    let mut input = Input { data, at: 0 };
    if input.take(4)? != [0x7f, 0, 10, 0] { return None; }
    let count = input.u32()?;
    if !(1..=8000).contains(&count) { return None; }
    let mut runs = Vec::new();
    for _ in 0..count {
        let run = read_object(&mut input)?;
        if run.kind != 31 { return None; }
        let [x,y] = run.coordinates(3,2)?;
        let [_,_,advance,_] = run.coordinates(2,4)?;
        let points = run.float(8)?;
        if !(0.1..=1000.0).contains(&points) || advance < 0.0 { return None; }
        let flag = |field| run.prop(field).and_then(|bytes| bytes.get(2)).is_some_and(|&v| v != 0);
        let weight = run.number(9)?;
        runs.push(crate::document::NativeTextRun {
            text: qstring(run.prop(6)?)?, baseline: Point { x, y }, advance, points,
            family: qstring(run.prop(7)?)?, bold: if weight <= 99 { weight >= 63 } else { weight >= 600 },
            italic: flag(10), underline: flag(11), color: qcolor(run.prop(5)?)?,
        });
    }
    // ActivInspire can leave an obsolete layout cache next to updated HTML.
    let actual = runs.iter().flat_map(|run| run.text.chars()).filter(|c| !c.is_whitespace());
    (input.at == data.len() && actual.eq(text.chars().filter(|c| !c.is_whitespace()))).then_some(runs)
}

fn image_catalog(data: &[u8]) -> Option<(HashMap<u32, String>, HashMap<u32, String>)> {
    let objects = read_objects(data)?;
    let document = objects.iter().find(|object| object.kind == 1)?;
    let catalog = embedded(document.prop(7)?, 16)?;
    Some((catalog.prop(6).and_then(read_picture_index).unwrap_or_default(),
          catalog.prop(11).and_then(read_picture_index).unwrap_or_default()))
}

fn read_picture_index(data: &[u8]) -> Option<HashMap<u32, String>> {
    let mut input = Input { data, at: 0 };
    if input.take(4)? != [0x7f, 0, 3, 0] { return None; }
    let count = input.u32()?;
    if count > 65_536 { return None; }
    let mut files = HashMap::new();
    for _ in 0..count {
        let id = input.u32()?;
        let mut string = || (input.u16()? == 1).then(|| input.wide()).flatten();
        let _resource = string()?;
        let image = string()?.to_ascii_lowercase();
        let _digest = string()?;
        input.u32()?;
        if !image.is_empty() { files.insert(id, image); }
    }
    (input.at == data.len()).then_some(files)
}

fn normalized_image(bytes: Vec<u8>) -> Option<(Vec<u8>, bool)> {
    let decoded = decode_image(&bytes).ok()?;
    // ActivInspire can store every full-size page background as an uncompressed BMP.
    // Compress these resources without changing pixel dimensions or colors.
    if bytes.starts_with(b"BM") {
        let white = decoded.data().iter().all(|&channel| channel == 255);
        Some((decoded.encode_png().ok()?, white))
    } else {
        Some((bytes, false))
    }
}

fn placed_picture(
    image: Arc<str>, [x, y, w, h]: [f32; 4], transform: &Transformation, space: &PageSpace,
) -> Option<Item> {
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    let origin = space.point(transform.point(x, y))?;
    let top_end = space.point(transform.point(x + w, y))?;
    let left_end = space.point(transform.point(x, y + h))?;
    let bottom_end = space.point(transform.point(x + w, y + h))?;
    let start = Point {
        x: origin.x.min(top_end.x).min(left_end.x).min(bottom_end.x),
        y: origin.y.min(top_end.y).min(left_end.y).min(bottom_end.y),
    };
    let end = Point {
        x: origin.x.max(top_end.x).max(left_end.x).max(bottom_end.x),
        y: origin.y.max(top_end.y).max(left_end.y).max(bottom_end.y),
    };
    if start.x >= end.x || start.y >= end.y {
        return None;
    }
    let placement = RasterPlacement {
        origin,
        across: top_end - origin,
        down: left_end - origin,
        viewport: space.viewport()?, video_mp4: None,
    };
    Some(Item::Raster { start, end, image, placement: Some(placement) })
}

fn thumbnail_picture(
    thumbnail: &tiny_skia::Pixmap, [x, y, w, h]: [f32; 4],
    transform: &Transformation, space: &PageSpace,
) -> Option<Item> {
    let scale_x = thumbnail.width() as f32 / space.width;
    let scale_y = thumbnail.height() as f32 / space.height;
    if w <= 0.0 || h <= 0.0 || transform.sx <= 0.0 || transform.sy <= 0.0
        || transform.sin.abs() > 0.0001 || transform.cos < 0.9999
        || (scale_x / scale_y - 1.0).abs() > 0.02
    {
        return None;
    }
    let [x0, y0] = transform.point(x, y);
    let [x1, y1] = transform.point(x + w, y + h);
    let left = (x0 * scale_x).round().clamp(0.0, thumbnail.width() as f32) as u32;
    let top = (y0 * scale_y).round().clamp(0.0, thumbnail.height() as f32) as u32;
    let right = (x1 * scale_x).round().clamp(0.0, thumbnail.width() as f32) as u32;
    let bottom = (y1 * scale_y).round().clamp(0.0, thumbnail.height() as f32) as u32;
    let rect = tiny_skia::IntRect::from_ltrb(left as i32, top as i32, right as i32, bottom as i32)?;
    let region = thumbnail.clone_rect(rect)?;
    let image = STANDARD.encode(region.encode_png().ok()?).into();
    let start = space.point([left as f32 / scale_x, top as f32 / scale_y])?;
    let end = space.point([right as f32 / scale_x, bottom as f32 / scale_y])?;
    Some(Item::Raster { start, end, image, placement: None })
}

struct PageSpace {
    width: f32,
    height: f32,
    scale: f32,
    left: f32,
    top: f32,
}

impl PageSpace {
    fn new([width, height]: [f32; 2]) -> Option<Self> {
        if width <= 0.0 || height <= 0.0 {
            return None;
        }
        let scale = (WIDTH as f32 / width).min(HEIGHT as f32 / height);
        Some(Self {
            width, height, scale,
            left: (WIDTH as f32 - width * scale) / 2.0,
            top: (HEIGHT as f32 - height * scale) / 2.0,
        })
    }

    fn point(&self, [x, y]: [f32; 2]) -> Option<Point> {
        let point = Point { x: self.left + x * self.scale, y: self.top + y * self.scale };
        (point.x.abs() <= 10_000.0 && point.y.abs() <= 10_000.0).then_some(point)
    }

    fn viewport(&self) -> Option<[Point; 2]> {
        Some([self.point([0.0, 0.0])?, self.point([self.width, self.height])?])
    }
}

struct Transformation {
    dx: f32,
    dy: f32,
    sx: f32,
    sy: f32,
    sin: f32,
    cos: f32,
}

impl Transformation {
    fn for_object(object: &Object<'_>) -> Option<Self> {
        let transform = object.prop(2).and_then(|bytes| embedded(bytes, OBJECT_TRANSFORM))?;
        let [dx, dy] = transform.coordinates(2, 2).unwrap_or([0.0, 0.0]);
        let [mut sx, mut sy] = transform.coordinates(4, 2).unwrap_or([1.0, 1.0]);
        if transform.prop(5).and_then(|value| value.get(2)).is_some_and(|&value| value != 0) {
            sx = -sx;
        }
        if transform.prop(6).and_then(|value| value.get(2)).is_some_and(|&value| value != 0) {
            sy = -sy;
        }
        let (sin, cos) = transform.float(3).unwrap_or(0.0).sin_cos();
        Some(Self { dx, dy, sx, sy, sin, cos })
    }

    fn point(&self, x: f32, y: f32) -> [f32; 2] {
        let (x, y) = (x * self.sx, y * self.sy);
        [self.dx + self.cos * x - self.sin * y, self.dy + self.sin * x + self.cos * y]
    }
}

// A group can be kept as one editable object only when its visible descendants are
// contiguous in paint order. Interleaved groups remain separate to preserve stacking.
fn grouped_layers(mut layers: Vec<(usize, Item)>, parents: &[Option<usize>], report: &mut Report) -> Vec<Item> {
    let mut extents = vec![(usize::MAX, 0usize, 0usize); parents.len()];
    for (position, (order, _)) in layers.iter().enumerate() {
        let mut group = parents[*order];
        while let Some(index) = group {
            let (first, last, count) = &mut extents[index];
            *first = (*first).min(position);
            *last = position;
            *count += 1;
            group = parents[index];
        }
    }

    fn finish(stack: &mut Vec<(usize, Vec<Item>)>, roots: &mut Vec<Item>, report: &mut Report) {
        let Some((_, mut members)) = stack.pop() else { return };
        let item = if members.len() >= 2 {
            report.groups_preserved += 1;
            Item::Collection { members, locked: false, grouped: true }
        } else if let Some(item) = members.pop() {
            item
        } else {
            return;
        };
        stack.last_mut().map_or(roots, |(_, members)| members).push(item);
    }

    let mut roots = Vec::new();
    let mut stack: Vec<(usize, Vec<Item>)> = Vec::new();
    let mut ancestry = Vec::new();
    for (order, item) in layers.drain(..) {
        ancestry.clear();
        let mut group = parents[order];
        while let Some(index) = group {
            let (first, last, count) = extents[index];
            if count > 1 && count == last + 1 - first { ancestry.push(index); }
            group = parents[index];
        }
        ancestry.reverse();
        ancestry.truncate(12);
        let same = stack.iter().zip(&ancestry).take_while(|((at, _), wanted)| at == *wanted).count();
        while stack.len() > same { finish(&mut stack, &mut roots, report); }
        stack.extend(ancestry[same..].iter().map(|&index| (index, Vec::new())));
        stack.last_mut().map_or(&mut roots, |(_, members)| members).push(item);
    }
    while !stack.is_empty() { finish(&mut stack, &mut roots, report); }
    roots
}

#[cfg(test)]
#[test]
fn groups_keep_editable_children_without_reordering_interleaved_objects() {
    let shape = |x| Item::Panel { start: Point { x, y: 0.0 }, end: Point { x: x + 1.0, y: 1.0 },
        color: [0; 3], activity: None, appearance: None };
    let parents = [None, Some(0), Some(0), None];
    let mut report = Report::default();
    let result = grouped_layers(vec![(1, shape(1.0)), (2, shape(2.0)), (3, shape(3.0))], &parents, &mut report);
    assert!(matches!(&result[0], Item::Collection { members, grouped: true, .. }
        if members == &[shape(1.0), shape(2.0)]));
    assert_eq!(report.groups_preserved, 1);
    let result = grouped_layers(vec![(1, shape(1.0)), (3, shape(3.0)), (2, shape(2.0))], &parents, &mut report);
    assert_eq!(result, vec![shape(1.0), shape(3.0), shape(2.0)]);
}

struct Node {
    kind: u16,
    object: u32,
    group: Option<usize>,
}

fn read_nodes(data: &[u8]) -> Option<(Node, Vec<Node>)> {
    if !data.starts_with(NODE_TREE) || u16_at(data, 8)? != 1 {
        return None;
    }
    let mut stream = Input { data, at: 12 };
    if stream.byte()? != b'N' {
        return None;
    }
    stream.u32()?;
    let root = Node { kind: stream.u16()?, object: stream.u32()?, group: None };
    let mut ancestry = vec![None];
    let mut nodes = Vec::new();
    loop {
        match stream.byte()? {
            b'N' => {
                if ancestry.len() >= 96 || nodes.len() >= 16_384 {
                    return None;
                }
                stream.u32()?;
                let kind = stream.u16()?;
                let group = *ancestry.last()?;
                let next_group = if kind == OBJECT_GROUP { Some(nodes.len()) } else { group };
                nodes.push(Node { kind, object: stream.u32()?, group });
                ancestry.push(next_group);
            }
            b'n' => {
                ancestry.pop()?;
                if ancestry.is_empty() {
                    return Some((root, nodes));
                }
            }
            b'S' => {
                stream.u32()?;
                if stream.byte()? != b's' {
                    return None;
                }
            }
            _ => return None,
        }
    }
}

struct Object<'a> {
    id: u32,
    kind: u16,
    props: BTreeMap<u16, &'a [u8]>,
}

impl<'a> Object<'a> {
    fn prop(&self, field: u16) -> Option<&'a [u8]> {
        self.props.get(&field).copied()
    }

    fn number(&self, field: u16) -> Option<u32> {
        u32_at(self.prop(field)?, 2)
    }

    fn float(&self, field: u16) -> Option<f32> {
        let [value] = self.coordinates(field, 2)?;
        Some(value)
    }

    fn coordinates<const N: usize>(&self, field: u16, start: usize) -> Option<[f32; N]> {
        coordinates(self.prop(field)?, start)
    }
}

fn read_objects(data: &[u8]) -> Option<Vec<Object<'_>>> {
    if !data.starts_with(BAMBOO) || u16_at(data, 8)? != 1 {
        return None;
    }
    let mut stream = Input { data, at: 12 };
    let mut objects = Vec::new();
    while stream.at < data.len() && objects.len() < 16_384 {
        objects.push(read_object(&mut stream)?);
    }
    Some(objects)
}

fn embedded(data: &[u8], kind: u16) -> Option<Object<'_>> {
    let mut stream = Input { data, at: 4 };
    let object = read_object(&mut stream)?;
    (object.kind == kind).then_some(object)
}

fn read_object<'a>(stream: &mut Input<'a>) -> Option<Object<'a>> {
    if stream.byte()? != b'O' {
        return None;
    }
    let kind = stream.u16()?;
    let id = stream.u32()?;
    let mut lengths = VecDeque::new();
    let mut props = BTreeMap::new();
    loop {
        match stream.byte()? {
            b'o' => return Some(Object { id, kind, props }),
            b'M' => {
                let count = stream.u32()? as usize;
                if count > 512 || lengths.len() + count > 512 {
                    return None;
                }
                for _ in 0..count {
                    lengths.push_back(stream.u32()? as usize);
                }
                if stream.byte()? != b'm' {
                    return None;
                }
            }
            tag @ (b'P' | b'U') => {
                let length = lengths.pop_front()?.checked_sub(2)?;
                let value = stream.take(length)?;
                if stream.byte()? != tag.to_ascii_lowercase() {
                    return None;
                }
                if tag == b'P' {
                    let field = u16_at(value, 0)?;
                    props.insert(field, value.get(2..)?);
                }
            }
            b'R' => {
                stream.u32()?;
                if stream.byte()? != b'r' {
                    return None;
                }
            }
            b'C' => {
                stream.take(8)?;
                if stream.data.get(stream.at) != Some(&b'c') {
                    stream.take(6)?;
                }
                if stream.byte()? != b'c' {
                    return None;
                }
            }
            _ => return None,
        }
    }
}

fn coordinates<const N: usize>(data: &[u8], start: usize) -> Option<[f32; N]> {
    let bytes = data.get(start..start.checked_add(8 * N)?)?;
    let mut output = [0.0; N];
    for (number, raw) in output.iter_mut().zip(bytes.chunks_exact(8)) {
        let value = f64::from_le_bytes(raw.try_into().ok()?) as f32;
        if !value.is_finite() {
            return None;
        }
        *number = value;
    }
    Some(output)
}

fn qcolor(bytes: &[u8]) -> Option<[u8; 3]> {
    (u16_at(bytes, 0)? == 67).then(|| bytes.get(2..5)?.try_into().ok()).flatten()
}

fn qstring(data: &[u8]) -> Option<String> {
    if u16_at(data, 0)? != 10 {
        return None;
    }
    Input { data, at: 4 }.wide()
}
