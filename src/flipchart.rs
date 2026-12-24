use crate::document::{Background, Document, HEIGHT, ImportedTextStyle, Item, Page, Point, TextAlignment, WIDTH};
use crate::render::decode_image;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use flate2::read::ZlibDecoder;
use image::{ExtendedColorType, ImageEncoder, codecs::png::PngEncoder};
use std::{collections::{BTreeMap, HashMap, HashSet}, io::{Cursor, Read}, ops::Range, sync::Arc};

mod bamboo;
mod writer;
pub use writer::{write, open_saved, write_with_original, original_bytes};

const BAMBOO: &[u8] = b" Bamboo ";
const NODE_TREE: &[u8] = b"# culm #";
const ENTRY_LIMIT: usize = 32 * 1024 * 1024;
const MAX_PAGES: usize = 200;
const MAX_ENTRIES: usize = 16_384;

pub fn open(data: &[u8], title: String) -> Result<Document, String> {
    let (pages, report) = if data.starts_with(BAMBOO) {
        open_bamboo(data)
    } else if data.starts_with(b"PK\x03\x04") {
        open_zip(data)
    } else {
        Err("Signature Flipchart inconnue. Vérifiez le fichier d’origine.".into())
    }?;
    let document = Document {
        version: 1, title, pages, import_note: Some(report.message()),
        import_warning: report.preview > 0 || report.missing > 0 || report.skipped > 0,
        pdf_source: None,
    };
    document.validate().map_err(str::to_owned)?;
    Ok(document)
}

#[derive(Default)]
struct Report {
    editable: usize,
    text: usize,
    images: usize,
    preview: usize,
    preview_assets: usize,
    missing: usize,
    skipped: usize,
    videos: usize,
    annotations: usize,
    shapes: usize,
    empty_shapes: usize,
    details: Vec<String>,
    backing_plates: usize,
    groups: usize,
    groups_preserved: usize,
}

impl Report {
    fn message(&self) -> String {
        let total = self.editable + self.preview + self.missing;
        let mut lines = vec![format!("Pages ouvertes : {total}.")];
        if self.editable > 0 {
            lines.push(format!(
                "Pages reconstruites avec objets : {}. Blocs de texte : {}. Images d’origine : {}.",
                self.editable, self.text, self.images,
            ));
        }
        if self.preview > 0 {
            lines.push(format!(
                "Pages en aperçu : {}. Leur fond provient de la vignette du fichier et peut être annoté.",
                self.preview,
            ));
        }
        if self.preview_assets > 0 {
            lines.push(format!(
                "Images rétablies à partir des vignettes basse résolution : {}.",
                self.preview_assets,
            ));
        }
        if self.videos > 0 { lines.push(format!("Vidéos MP4 intégrées récupérées : {}.", self.videos)); }
        if self.annotations > 0 {
            lines.push(format!("Tracés manuscrits récupérés : {}.", self.annotations));
        }
        if self.shapes > 0 {
            lines.push(format!("Formes vectorielles récupérées : {}.", self.shapes));
        }
        if self.backing_plates > 0 {
            lines.push(format!("Supports de fond ou de texte redondants reconstitués : {}.", self.backing_plates));
        }
        if self.empty_shapes > 0 { lines.push(format!("Formes sans tracé ni dimensions dans le fichier : {}.", self.empty_shapes)); }
        if self.groups_preserved > 0 {
            lines.push(format!("Groupes éditables restaurés : {}.", self.groups_preserved));
        }
        if self.groups > self.groups_preserved {
            lines.push(format!("Groupes conservés sous forme d’objets indépendants : {}.", self.groups - self.groups_preserved));
        }
        if self.missing > 0 {
            lines.push(format!("Pages sans aperçu exploitable : {}. Leur emplacement a été conservé.", self.missing));
        }
        if self.skipped > 0 {
            lines.push(format!("Objets de page non récupérés : {}.", self.skipped));
        }
        lines.extend(self.details.iter().cloned());
        lines.push("La mise en forme des textes peut varier. Les actions, animations et certains médias interactifs demandent ActivInspire.".into());
        lines.join("\n")
    }

    fn fallback(&mut self, image: Option<Vec<u8>>) -> Page {
        let mut page = Page::new(Background::White);
        page.image = image
            .filter(|data| decode_image(data).is_ok())
            .map(|data| STANDARD.encode(data).into());
        if page.image.is_some() {
            self.preview += 1;
        } else {
            self.missing += 1;
        }
        page
    }
}

fn open_zip(data: &[u8]) -> Result<(Vec<Page>, Report), String> {
    let mut zip = zip::ZipArchive::new(Cursor::new(data))
        .map_err(|error| format!("Archive Flipchart illisible. {error}"))?;
    if zip.len() > MAX_ENTRIES {
        return Err("Le Flipchart contient trop d’entrées.".into());
    }
    let names: HashMap<_, _> = zip.file_names().map(|name| (name.to_ascii_lowercase(), name.to_owned())).collect();
    let available = page_entries(names.keys().map(String::as_str));
    let info = zip_entry(&mut zip, &names, "info");
    let index = info.as_deref().and_then(penpad_index);
    let ids = match &index {
        Some(index) if !index.ids.is_empty() && index.ids.iter().all(|id| available.contains(id)) => index.ids.clone(),
        Some(index) if !index.ids.is_empty() && index.ids.iter().all(|id| id.checked_add(1).is_some_and(|id| available.contains(&id))) => {
            index.ids.iter().map(|id| id + 1).collect()
        }
        _ => available,
    };
    check_pages(&ids)?;
    let mut images = HashMap::new();
    let mut report = Report::default();
    let mut pages = Vec::with_capacity(ids.len());
    for id in ids {
        let native = index.as_ref().and_then(|index| {
            let bytes = zip_entry(&mut zip, &names, &format!("{id}.fpg"))?;
            legacy_page(&bytes, index, &mut report, |reference| {
                images.entry(reference.to_ascii_lowercase()).or_insert_with(|| {
                    let data = zip_entry(&mut zip, &names, reference)?;
                    legacy_image(&data)
                }).clone()
            })
        });
        pages.push(native.unwrap_or_else(|| {
            report.fallback(zip_entry(&mut zip, &names, &format!("{id}.thm")))
        }));
    }
    accessible(pages, report)
}

fn open_bamboo(data: &[u8]) -> Result<(Vec<Page>, Report), String> {
    let entries = bamboo_entries(data).ok_or("Archive Bamboo incomplète, protégée ou illisible.")?;
    let available = page_entries(entries.keys().map(String::as_str));
    let ids = entries.iter()
        .filter(|(name, _)| name.ends_with(".in"))
        .find_map(|(_, entry)| bamboo_data(data, entry).and_then(|bytes| bamboo_order(&bytes)))
        .unwrap_or(available);
    check_pages(&ids)?;
    let mut report = Report::default();
    let mut originals = bamboo::Originals::new(data, &entries);
    let pages = ids.into_iter().enumerate().map(|(index, id)| {
        let skipped = report.skipped;
        let preview_assets = report.preview_assets;
        let native = originals.page(id, &mut report);
        let lost = report.skipped - skipped;
        let restored = report.preview_assets - preview_assets;
        let detail = if !entries.contains_key(&format!("{id}.fpg")) {
            Some(format!("données de page absentes de l’archive ({id}.fpg)"))
        } else if restored > 0 {
            Some(format!(
                "{restored} image(s) issue(s) de la vignette sur {lost} objet(s) d’origine manquant(s)"
            ))
        } else if lost > 0 {
            Some(format!("{lost} objet(s) non récupéré(s)"))
        } else if native.is_none() {
            Some("données de page illisibles".into())
        } else { None };
        if let Some(detail) = detail { report.details.push(format!("Page {} — {detail}.", index + 1)); }
        let mut page = native.unwrap_or_else(|| {
            report.fallback(entries.get(&format!("{id}.thm")).and_then(|entry| bamboo_data(data, entry)))
        });
        page.flipchart_origin = Some(id);
        page
    }).collect();
    accessible(pages, report)
}

fn accessible(pages: Vec<Page>, report: Report) -> Result<(Vec<Page>, Report), String> {
    if report.editable + report.preview == 0 {
        return Err("Les pages ont été repérées, mais ce Flipchart ne contient aucun aperçu ou objet lisible.".into());
    }
    Ok((pages, report))
}

fn check_pages(ids: &[u32]) -> Result<(), String> {
    match ids.len() {
        0 => Err("Aucune page Flipchart trouvée.".into()),
        n if n > MAX_PAGES => Err(format!("Le Flipchart dépasse la limite de {MAX_PAGES} pages.")),
        _ => Ok(()),
    }
}

fn page_entries<'a>(names: impl Iterator<Item = &'a str>) -> Vec<u32> {
    let mut ids: Vec<_> = names.filter_map(|name| {
        name.strip_suffix(".fpg").or_else(|| name.strip_suffix(".thm"))?.parse().ok()
    }).collect();
    ids.sort_unstable();
    ids.dedup();
    ids
}

fn zip_entry(zip: &mut zip::ZipArchive<Cursor<&[u8]>>, names: &HashMap<String, String>, name: &str) -> Option<Vec<u8>> {
    let mut entry = zip.by_name(names.get(&name.to_ascii_lowercase())?).ok()?;
    if entry.size() > ENTRY_LIMIT as u64 {
        return None;
    }
    let size = entry.size() as usize;
    let mut bytes = Vec::with_capacity(size);
    entry.by_ref().take((size + 1) as u64).read_to_end(&mut bytes).ok()?;
    (bytes.len() == size).then_some(bytes)
}

struct BambooEntry {
    record_start: usize,
    range: Range<usize>,
    unpacked: usize,
    compressed: bool,
}

fn bamboo_entries(data: &[u8]) -> Option<BTreeMap<String, BambooEntry>> {
    if !data.starts_with(BAMBOO) {
        return None;
    }
    let mut cursor = Input { data, at: 10 };
    cursor.wide()?;
    cursor.wide()?;
    if cursor.u16()? != 0 {
        return None;
    }
    cursor.u16()?;
    let mut entries = BTreeMap::new();
    while cursor.at < data.len() && entries.len() < MAX_ENTRIES {
        let record_start = cursor.at;
        let name = cursor.wide()?.to_ascii_lowercase();
        for _ in 0..3 {
            cursor.wide()?;
        }
        let unpacked = usize::try_from(cursor.u64()?).ok()?;
        let compressed = cursor.byte()? != 0;
        let stored = if compressed { usize::try_from(cursor.u64()?).ok()? } else { unpacked };
        let start = cursor.at;
        cursor.take(stored)?;
        entries.insert(name, BambooEntry { record_start, range: start..cursor.at, unpacked, compressed });
    }
    (cursor.at == data.len()).then_some(entries)
}

fn bamboo_data(data: &[u8], entry: &BambooEntry) -> Option<Vec<u8>> {
    bamboo_data_with_limit(data, entry, ENTRY_LIMIT)
}

fn bamboo_data_with_limit(data: &[u8], entry: &BambooEntry, limit: usize) -> Option<Vec<u8>> {
    if entry.unpacked > limit {
        return None;
    }
    let bytes = data.get(entry.range.clone())?;
    if !entry.compressed {
        return Some(bytes.to_vec());
    }
    let expected = u32::from_be_bytes(bytes.get(..4)?.try_into().ok()?) as usize;
    if expected != entry.unpacked {
        return None;
    }
    let mut out = Vec::with_capacity(expected);
    ZlibDecoder::new(bytes.get(4..)?).take((expected + 1) as u64).read_to_end(&mut out).ok()?;
    (out.len() == expected).then_some(out)
}

fn bamboo_order(data: &[u8]) -> Option<Vec<u32>> {
    if !data.starts_with(NODE_TREE) || u16_at(data, 8)? != 1 {
        return None;
    }
    let mut cursor = Input { data, at: 12 };
    let mut depth = 0u32;
    let mut pages = Vec::new();
    let mut seen = HashSet::new();
    while cursor.at < data.len() {
        match cursor.byte()? {
            b'N' => {
                let id = cursor.u32()?;
                let kind = cursor.u16()?;
                cursor.u32()?;
                if depth == 0 && kind != 1 {
                    return None;
                }
                if depth == 1 && kind == 2 && seen.insert(id) {
                    pages.push(id);
                }
                depth += 1;
            }
            b'n' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    break;
                }
            }
            b'S' => {
                cursor.u32()?;
                if cursor.byte()? != b's' {
                    return None;
                }
            }
            _ => return None,
        }
    }
    (depth == 0 && !pages.is_empty()).then_some(pages)
}

struct LegacyIndex {
    width: f32,
    height: f32,
    ids: Vec<u32>,
}

fn penpad_index(data: &[u8]) -> Option<LegacyIndex> {
    if !data.starts_with(b"PENPAD") || u32_at(data, 6)? != 10 {
        return None;
    }
    let width = f32::from(u16_at(data, 10)?);
    let height = f32::from(u16_at(data, 12)?);
    let count = u32_at(data, 14)? as usize;
    if width == 0.0 || height == 0.0 || count == 0 || count > MAX_PAGES {
        return None;
    }
    let page_table = |start: usize, stride: usize| {
        let mut ids = Vec::with_capacity(count);
        let mut seen = HashSet::new();
        for i in 0..count {
            let record = start + stride * i;
            let id = u32_at(data, record)?;
            if u32_at(data, record + 4)? != id || !seen.insert(id) {
                return None;
            }
            ids.push(id);
        }
        Some(ids)
    };
    let ids = page_table(20, 10).or_else(|| page_table(18, 12)).unwrap_or_default();
    Some(LegacyIndex { width, height, ids })
}

struct LegacyReference<'a> {
    name: &'a str,
    start: Point,
    end: Point,
    record: usize,
    after_name: usize,
}

fn legacy_references(data: &[u8]) -> Vec<LegacyReference<'_>> {
    let mut refs = Vec::new();
    for (suffix, bytes) in data.windows(6).enumerate() {
        if !bytes.eq_ignore_ascii_case(b".ao2.1") {
            continue;
        }
        let start = data[..suffix].iter().rposition(|byte| {
            !byte.is_ascii_alphanumeric() && !matches!(*byte, b'-' | b'_')
        }).map_or(0, |index| index + 1);
        if let Some(reference) = legacy_reference(data, start, suffix + 6) {
            refs.push(reference);
        }
        if refs.len() == 4096 {
            break;
        }
    }
    refs
}

fn legacy_reference(data: &[u8], start: usize, end: usize) -> Option<LegacyReference<'_>> {
    let record = start.checked_sub(200)?;
    if *data.get(record)? != 50 || usize::from(u16_at(data, start - 2)?) != end - start {
        return None;
    }
    let name = std::str::from_utf8(data.get(start..end)?).ok()?;
    let coord = |offset| i32_at(data, record + offset).map(|value| value as f32);
    let p0 = Point { x: coord(1)?, y: coord(5)? };
    let p1 = Point { x: coord(9)? + 1.0, y: coord(13)? + 1.0 };
    if p1.x <= p0.x || p1.y <= p0.y || [p0.x, p0.y, p1.x, p1.y].into_iter().any(|v| v.abs() > 25_000.0) {
        return None;
    }
    Some(LegacyReference { name, start: p0, end: p1, record, after_name: end })
}

fn legacy_page(
    bytes: &[u8], index: &LegacyIndex, report: &mut Report,
    mut image: impl FnMut(&str) -> Option<LegacyImage>,
) -> Option<Page> {
    if u32_at(bytes, 0)? != 10 {
        return None;
    }
    let refs = legacy_references(bytes);
    let cover = |item: &LegacyReference<'_>| {
        item.start.x.abs() <= 2.0 && item.start.y.abs() <= 2.0
            && item.end.x >= index.width * 0.95 && item.end.y >= index.height * 0.95
            && ((item.end.x / item.end.y) - index.width / index.height).abs() < 0.15
    };
    let bounds = refs.iter().rfind(|item| cover(item));
    let width = bounds.map_or(index.width, |item| item.end.x);
    let height = bounds.map_or(index.height, |item| item.end.y);
    let scale = (WIDTH as f32 / width).min(HEIGHT as f32 / height);
    let left = (WIDTH as f32 - width * scale) / 2.0;
    let top = (HEIGHT as f32 - height * scale) / 2.0;
    let map = |p: Point| Point { x: (left + p.x * scale).clamp(-9999.0, 9999.0), y: (top + p.y * scale).clamp(-9999.0, 9999.0) };
    let mut page = Page::new(Background::White);
    let mut covers = Vec::new();
    let mut content = Vec::new();
    let mut text_count = 0;
    let mut image_count = 0;
    let mut text_objects = Vec::new();
    for (start, _) in bytes.windows(6).enumerate().filter(|(_, b)| b.eq_ignore_ascii_case(b"<html>")) {
        let coords = start.checked_sub(243);
        let bounds = coords.and_then(|at| {
            if u16_at(bytes, at.checked_sub(2)?)? != 2 || bytes.get(at..at+8)? != bytes.get(at+16..at+24)? { return None; }
            let point = |n| i32_at(bytes, at+n).map(|v| v as f32);
            Some((Point { x: point(0)?, y: point(4)? }, Point { x: point(8)?+1.0, y: point(12)?+1.0 }))
        }).filter(|(a,b)| b.x > a.x && b.y > a.y);
        if let Some(text) = legacy_text(&bytes[start..]) {
            text_objects.push((start, bounds, text));
        } else { report.skipped += 1; }
    }
    for (i, element) in refs.iter().enumerate() {
        let start = map(element.start);
        let end = map(element.end);
        if start.x >= end.x || start.y >= end.y {
            continue;
        }
        let limit = refs.get(i + 1).map_or(bytes.len(), |next| next.record);
        let has_text = text_objects.iter().any(|(at, bounds, _)| bounds.is_none() && (element.after_name..limit).contains(at));
        let asset = image(element.name);
        let item = match asset {
            Some(LegacyImage::Raster(image)) => {
                image_count += 1;
                Some(Item::Raster { start, end, image, placement: None })
            }
            Some(LegacyImage::Solid([255, 255, 255])) if has_text || cover(element) => None,
            Some(LegacyImage::Solid(color)) => Some(Item::Panel { start, end, color, activity: None, appearance: None }),
            None if has_text => None,
            None => {
                report.skipped += 1;
                None
            }
        };
        if let Some(item) = item {
            if cover(element) {
                covers.push(item);
            } else {
                content.push((element.record, item));
            }
        }
    }
    for (at, bounds, text) in text_objects {
        let Some((a,b)) = bounds.or_else(|| refs.iter().rev().find(|r| r.after_name <= at).map(|r| (r.start,r.end))) else {
            report.skipped += 1;
            continue;
        };
        let (start,end) = (map(a),map(b));
        let size = (text.points * (96.0 / 72.0) * scale).clamp(2.0, 200.0);
        let style = text.style((end.x - start.x).max(size), (end.y - start.y).max(size));
        content.push((at, Item::Text { position: start, text: text.content, color: text.color, size, style: Some(style) }));
        text_count += 1;
    }
    for (offset, _) in bytes.windows(2).enumerate().filter(|(_, tag)| *tag == [0, 1]) {
        if let Some(item) = legacy_stroke(&bytes[offset + 2..], scale, &map) {
            content.push((offset, item));
            report.annotations += 1;
        }
    }
    content.sort_by_key(|(at, _)| *at);
    if covers.is_empty() && content.is_empty() {
        return None;
    }
    page.items = covers.into();
    page.items_mut().extend(content.into_iter().map(|(_, item)| item));
    report.editable += 1;
    report.text += text_count;
    report.images += image_count;
    Some(page)
}

fn legacy_stroke(data: &[u8], scale: f32, map: &impl Fn(Point) -> Point) -> Option<Item> {
    if data.get(..8)? != data.get(16..24)? || u16_at(data, 90)? != 1 { return None; }
    let count = u32_at(data, 92)? as usize;
    let width = u16_at(data, 56)?;
    if !(2..=100_000).contains(&count) || !(1..=128).contains(&width) || u32_at(data, 96)? != 0 { return None; }
    let [x,y,right,bottom] = [i32_at(data,0)?, i32_at(data,4)?, i32_at(data,8)?, i32_at(data,12)?];
    let mut points = Vec::new();
    for pair in data.get(100..100 + count*8)?.chunks_exact(8) {
        let (px,py) = (i32_at(pair,0)? as i64,i32_at(pair,4)? as i64);
        if px < i64::from(x)-1 || px > i64::from(right)+1 || py < i64::from(y)-1 || py > i64::from(bottom)+1 { return None; }
        points.push(map(Point { x: px as f32, y: py as f32 }));
    }
    Some(Item::Stroke { points, color: data.get(58..61)?.try_into().ok()?, width: (f32::from(width)*scale).clamp(0.1,250.0), marker:false })
}

#[derive(Clone)]
enum LegacyImage {
    Raster(Arc<str>),
    Solid([u8; 3]),
}

fn legacy_image(data: &[u8]) -> Option<LegacyImage> {
    if !data.starts_with(b"AS2OBJ") || *data.get(16)? != 50 {
        return None;
    }
    let width = u32_at(data, 85)?;
    let height = u32_at(data, 89)?;
    let length = width.checked_mul(height)? as usize;
    if length == 0 || length > 8_000_000 {
        return None;
    }
    let name_size = usize::from(u16_at(data, 214)?);
    let end_name = 216usize + name_size;
    let palette = data.get(end_name + 22..end_name + 790)?;
    let pixels = data.get(end_name + 806..end_name + 806 + length)?;
    if data.len().checked_sub(length)? != 1094 + 3 * name_size {
        return None;
    }
    let color = |index: u8| <[u8; 3]>::try_from(&palette[usize::from(index) * 3..][..3]).expect("palette RVB");
    if pixels.iter().all(|&pixel| pixel == pixels[0]) {
        return Some(LegacyImage::Solid(color(pixels[0])));
    }
    let rgb: Vec<u8> = pixels.rchunks_exact(width as usize)
        .flat_map(|row| row.iter().copied().flat_map(color)).collect();
    let mut png = Vec::new();
    PngEncoder::new(&mut png).write_image(&rgb, width, height, ExtendedColorType::Rgb8).ok()?;
    Some(LegacyImage::Raster(STANDARD.encode(png).into()))
}

struct LegacyText {
    content: String,
    points: f32,
    color: [u8; 3],
    bold: bool,
    family: String,
    italic: bool,
    underline: bool,
    alignment: TextAlignment,
}

impl LegacyText {
    fn style(&self, width: f32, height: f32) -> ImportedTextStyle {
        ImportedTextStyle {
            width, height, bold: self.bold, family: self.family.clone(),
            italic: self.italic, underline: self.underline, alignment: self.alignment, equation: false, spans: Vec::new(), native_layout: None,
        }
    }
}

fn legacy_text(data: &[u8]) -> Option<LegacyText> {
    let start = data.windows(6).position(|bytes| bytes.eq_ignore_ascii_case(b"<html>"))?;
    let end = data.get(start..)?.windows(7).position(|bytes| bytes.eq_ignore_ascii_case(b"</html>"))? + start + 7;
    if end - start > 100_000 {
        return None;
    }
    rich_text(&windows_1252(&data[start..end]))
}

fn rich_text(data: &str) -> Option<LegacyText> {
    let start = data.find("<html").or_else(|| data.find("<HTML")).unwrap_or(0);
    let html = data[start..].replace("&nbsp;", "&#160;");
    let markup = roxmltree::Document::parse(&html).ok()?;
    let body = markup.descendants().find(|node| node.has_tag_name("body"))?;
    let mut content = String::new();
    let mut points = 14.0;
    let mut color = [35, 40, 37];
    let mut bold = false;
    let mut family = String::new();
    let mut italic = false;
    let mut underline = false;
    let mut alignment = TextAlignment::Left;
    let first_text = body.descendants().find(|node| node.text().is_some_and(|text| {
        node.is_text() && !text.trim().is_empty()
    }));
    // A formatted span containing spaces can be a real text box. Ignore line
    // breaks and indentation inserted between elements by the HTML serializer.
    let spacing = first_text.is_none().then(|| body.descendants().find(|node| {
        node.is_text() && node.parent_element().is_some_and(|parent| {
            parent.has_tag_name("span") || parent.has_tag_name("p")
        }) && node.text().is_some_and(|text| !text.is_empty() && !text.contains(['\n', '\r', '\t']))
    })).flatten();
    let first_text = first_text.or(spacing)?;
    let ancestors: Vec<_> = first_text.ancestors().take_while(|node| *node != body)
        .filter(|node| node.is_element()).collect();
    for node in std::iter::once(body).chain(ancestors.into_iter().rev()) {
        bold |= node.has_tag_name("strong") || node.has_tag_name("b");
        italic |= node.has_tag_name("em") || node.has_tag_name("i");
        underline |= node.has_tag_name("u");
        if let Some(value) = node.attribute("align") { alignment = TextAlignment::from_html(value); }
        let Some(style) = node.attribute("style") else { continue };
        for declaration in style.split(';') {
            let Some((key, value)) = declaration.split_once(':') else { continue };
            let value = value.trim();
            match key.trim() {
                "font-size" => points = value.trim_end_matches("pt").parse().unwrap_or(points),
                "color" if value.len() == 7 && value.starts_with('#') => {
                    if let Ok(rgb) = u32::from_str_radix(&value[1..], 16) {
                        color = [(rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8];
                    }
                }
                "font-weight" => bold = value == "bold" || value.parse::<u16>().is_ok_and(|weight| weight >= 600),
                "font-family" => {
                    family = value.split(',').next().unwrap_or("").trim().trim_matches(['\'', '"'])
                        .chars().take(80).collect();
                }
                "font-style" => italic = matches!(value, "italic" | "oblique"),
                "text-decoration" => underline = value.split_whitespace().any(|token| token == "underline"),
                "text-align" => alignment = TextAlignment::from_html(value),
                _ => {}
            }
        }
    }
    for node in body.descendants() {
        if node.is_text() {
            let text = node.text()?;
            if !text.contains('\n') || !text.trim().is_empty() {
                content.push_str(text);
            }
        } else if node.has_tag_name("br") || (node.has_tag_name("p") && !content.ends_with('\n')) {
            content.push('\n');
        }
    }
    let content: String = spacing.and_then(|node| node.text()).unwrap_or(content.trim()).chars().take(8000).collect();
    (!content.is_empty() && f32::is_finite(points) && points > 0.0)
        .then_some(LegacyText { content, points, color, bold, family, italic, underline, alignment })
}

fn windows_1252(bytes: &[u8]) -> String {
    const EXTRA: [char; 32] = [
        '€', '\u{0081}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{008d}', 'Ž', '\u{008f}',
        '\u{0090}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{009d}', 'ž', 'Ÿ',
    ];
    if let Ok(text) = std::str::from_utf8(bytes) {
        return text.to_owned();
    }
    bytes.iter().map(|&byte| {
        if (0x80..=0x9f).contains(&byte) { EXTRA[usize::from(byte - 0x80)] } else { char::from(byte) }
    }).collect()
}

struct Input<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Input<'a> {
    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let end = self.at.checked_add(count)?;
        let bytes = self.data.get(self.at..end)?;
        self.at = end;
        Some(bytes)
    }

    fn byte(&mut self) -> Option<u8> { Some(self.take(1)?[0]) }
    fn u16(&mut self) -> Option<u16> { Some(u16::from_le_bytes(self.take(2)?.try_into().ok()?)) }
    fn u32(&mut self) -> Option<u32> { Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?)) }
    fn u64(&mut self) -> Option<u64> { Some(u64::from_le_bytes(self.take(8)?.try_into().ok()?)) }

    fn wide(&mut self) -> Option<String> {
        let length = self.u32()?;
        if length == u32::MAX {
            return Some(String::new());
        }
        if length % 2 != 0 || length > 65_536 {
            return None;
        }
        let words = self.take(length as usize)?.chunks_exact(2)
            .map(|chunk| u16::from_le_bytes([chunk[0], chunk[1]]));
        Some(char::decode_utf16(words).map(|ch| ch.unwrap_or(char::REPLACEMENT_CHARACTER)).collect())
    }
}

fn u16_at(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(data.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?))
}

fn i32_at(data: &[u8], at: usize) -> Option<i32> {
    Some(i32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{io::Write, path::Path};

    #[test]
    #[ignore = "compare un corpus local aux vignettes ActivInspire"]
    fn audit_bamboo_pages() {
        let paths: Vec<std::path::PathBuf> = serde_json::from_slice(
            &std::fs::read(std::env::var_os("TBIWAN_CORPUS").unwrap()).unwrap()
        ).unwrap();
        let out = std::path::PathBuf::from(std::env::var_os("TBIWAN_AUDIT_DIR").unwrap());
        std::fs::create_dir_all(&out).unwrap();
        let mut results = Vec::new();
        for (index, path) in paths.iter().enumerate() {
            let result = crate::files::open_document(path).and_then(|(document, _, source)| {
                let bytes = source.ok_or("Original absent")?;
                let entries = bamboo_entries(&bytes).ok_or("Archive Bamboo attendue")?;
                let ids = entries.iter().filter(|(name, _)| name.ends_with(".in"))
                    .find_map(|(_, e)| bamboo_order(&bamboo_data(&bytes, e)?)).ok_or("Index absent")?;
                if ids.len() != document.pages.len() { return Err("Nombre de pages différent".into()); }
                let renderer = crate::Renderer::new();
                for (n, (id, page)) in ids.iter().zip(&document.pages).enumerate() {
                    let prefix = format!("{index:03}-{n:03}");
                    renderer.composite(page, 320).save_png(out.join(format!("{prefix}.png"))).unwrap();
                    if let Some(reference) = entries.get(&format!("{id}.thm")).and_then(|e| bamboo_data(&bytes, e)) {
                        std::fs::write(out.join(format!("{prefix}.thm")), reference).unwrap();
                    }
                }
                Ok(serde_json::json!({"pages":ids.len(),"rapport":document.import_note}))
            });
            results.push(serde_json::json!({"fichier":path,"resultat":result}));
        }
        std::fs::write(out.join("rapport.json"), serde_json::to_vec_pretty(&results).unwrap()).unwrap();
        assert!(results.iter().all(|row| row["resultat"].get("Ok").is_some()));
    }

    #[test]
    #[ignore = "audit des archives de cours locales"]
    fn audit_course_archive() {
        let path = std::env::var("TBIWAN_AUDIT_ZIP").unwrap();
        let mut archive = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
        let directory = tempfile::tempdir().unwrap();
        let mut rows = Vec::new();
        let renderer = crate::Renderer::new();
        for index in 0..archive.len() {
            let mut entry = archive.by_index(index).unwrap();
            let name = entry.name().to_owned();
            if !name.to_ascii_lowercase().ends_with(".flipchart") { continue; }
            let mut bytes = Vec::new();
            entry.read_to_end(&mut bytes).unwrap();
            let path = directory.path().join("cours.flipchart");
            std::fs::write(&path, &bytes).unwrap();
            let row = match crate::files::open_document(&path) {
                Ok((document, _, source)) => {
                    let pages = document.pages.len();
                    let note = document.import_note.clone();
                    let mut tab = crate::Tab::new(document, None, 1, false);
                    tab.original_flipchart = source.map(|bytes| (1, bytes.into()));
                    tab.save_flipchart(&path, &renderer).unwrap();
                    assert_eq!(std::fs::read(&path).unwrap(), bytes);
                    for page in &tab.current.document.pages {
                        assert!(renderer.composite(page, 320).width() > 0);
                    }
                    tab.current.revision += 1;
                    tab.current.document.title = "Contrôle de réouverture".into();
                    let round_trip = tab.save_flipchart(&path, &renderer).and_then(|_| {
                        let exported = std::fs::read(&path).map_err(|error| error.to_string())?;
                        if original_bytes(&exported) != bytes { return Err("Original intégré divergent".into()); }
                        if open_saved(&exported)?.as_ref() != Some(&tab.current.document) { return Err("Copie éditable divergente".into()); }
                        let native = open(&exported, "Contrôle".into())?;
                        if native.pages.len() != pages { return Err("Nombre de pages différent".into()); }
                        let videos = |doc: &Document| doc.pages.iter().flat_map(|page| page.items.iter())
                            .filter_map(|item| item.raster_geometry()?.1.video_mp4).collect::<Vec<_>>();
                        if videos(&native) != videos(&tab.current.document) { return Err("Vidéo modifiée".into()); }
                        Ok(())
                    });
                    serde_json::json!({"nom":name,"pages":pages,"rapport":note,"copie_identique":true,"export_modifie":round_trip.err()})
                }
                Err(error) => serde_json::json!({"nom":name,"erreur":error}),
            };
            rows.push(row);
        }
        let output = std::env::var("TBIWAN_AUDIT_RESULT").unwrap();
        std::fs::write(output, serde_json::to_vec_pretty(&rows).unwrap()).unwrap();
        assert!(rows.iter().all(|row| row.get("erreur").is_none()));
    }

    #[test]
    fn zip_uses_penpad_page_order_instead_of_archive_order() {
        let mut archive = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default();
        let mut index = b"PENPAD".to_vec();
        index.extend_from_slice(&10_u32.to_le_bytes());
        index.extend_from_slice(&1440_u16.to_le_bytes());
        index.extend_from_slice(&810_u16.to_le_bytes());
        index.extend_from_slice(&2_u32.to_le_bytes());
        index.extend_from_slice(&[0; 2]);
        for id in [10_u32, 2] {
            index.extend_from_slice(&id.to_le_bytes());
            index.extend_from_slice(&id.to_le_bytes());
            index.extend_from_slice(&[0; 2]);
        }
        archive.start_file("info", options).unwrap();
        archive.write_all(&index).unwrap();
        for (page, color) in [(2, [255, 0, 0]), (10, [0, 0, 255])] {
            let mut png = Vec::new();
            PngEncoder::new(&mut png).write_image(&color, 1, 1, ExtendedColorType::Rgb8).unwrap();
            archive.start_file(format!("{page}.thm"), options).unwrap();
            archive.write_all(&png).unwrap();
        }
        let contents = archive.finish().unwrap().into_inner();
        let document = open(&contents, "Deux pages".into()).unwrap();

        assert_eq!(document.pages.len(), 2);
        let first = STANDARD.decode(document.pages[0].image.as_deref().unwrap()).unwrap();
        assert_eq!(decode_image(&first).unwrap().pixel(0, 0).unwrap().blue(), 255);
        assert!(document.import_note.unwrap().contains("Pages en aperçu : 2"));
    }

    #[test]
    fn bamboo_index_preserves_nonmonotonic_page_order() {
        fn push_node(bytes: &mut Vec<u8>, id: u32, kind: u16) {
            bytes.push(b'N');
            bytes.extend_from_slice(&id.to_le_bytes());
            bytes.extend_from_slice(&kind.to_le_bytes());
            bytes.extend_from_slice(&id.to_le_bytes());
        }

        let mut bytes = NODE_TREE.to_vec();
        bytes.extend_from_slice(&[1, 0, 7, 0]);
        push_node(&mut bytes, 1, 1);
        push_node(&mut bytes, 90, 2);
        bytes.push(b'n');
        push_node(&mut bytes, 12, 2);
        bytes.extend_from_slice(b"nn");
        assert_eq!(bamboo_order(&bytes), Some(vec![90, 12]));
    }

    #[test]
    fn richtext_import_recovers_text_and_basic_style() {
        let source = b"\0<html><body><p><span style='font-size:20pt;color:#123456;font-weight:600'>\xc9tape 1<br/>Suite &amp; fin</span></p></body></html>\0";
        let text = legacy_text(source).unwrap();
        assert_eq!(text.content, "Étape 1\nSuite & fin");
        assert_eq!(text.color, [0x12, 0x34, 0x56]);
        assert_eq!(text.points, 20.0);
        assert!(text.bold);
    }

    #[test]
    #[ignore = "utilise des cours ActivInspire externes au projet"]
    fn open_local_course() {
        let path = std::env::var_os("TBIWAN_CHECK_FLIPCHART").expect("chemin du cours");
        let (document, native, source) = crate::files::open_document(Path::new(&path)).unwrap();
        if let Some(output) = std::env::var_os("TBIWAN_CHECK_PDF") {
            crate::files::export_pdf(Path::new(&output), &document, &crate::Renderer::new()).unwrap();
        }
        let mut tab = crate::Tab::new(document.clone(), None, 1, false);
        tab.original_flipchart = source.map(|bytes| (1, bytes.into()));
        let copy_dir = tempfile::tempdir().unwrap();
        let copy = copy_dir.path().join("copie.flipchart");
        tab.save_flipchart(&copy, &crate::Renderer::new()).unwrap();
        assert_eq!(std::fs::read(&copy).unwrap(), std::fs::read(&path).unwrap());
        tab.current.revision += 1;
        tab.current.document.title = "Copie modifiée".into();
        tab.save_flipchart(&copy, &crate::Renderer::new()).unwrap();
        assert_eq!(crate::files::read(&copy).unwrap().0.title, "Copie modifiée");
        assert!(!native);
        let mut flattened = Vec::new();
        for item in document.pages.iter().flat_map(|page| page.items.iter()) {
            item.flatten_export(&mut flattened);
        }
        let text_count = flattened.iter().filter(|item| matches!(item.unrotated(), Item::Text { .. })).count();
        let image_count = flattened.iter().filter(|item| matches!(item.unrotated(), Item::Raster { .. })).count();
        let preview_count = document.pages.iter().filter(|page| page.image.is_some()).count();
        assert!(text_count + image_count + preview_count > 0);
        let report = document.import_note.as_deref().unwrap();
        println!("{report}");
        let expected = std::env::var("TBIWAN_CHECK_PAGES").unwrap().parse::<usize>().unwrap();
        assert_eq!(document.pages.len(), expected);
        if let Ok(images) = std::env::var("TBIWAN_CHECK_EXPECTED_IMAGES") {
            assert_eq!(image_count, images.parse::<usize>().unwrap());
        }
        if let Ok(expected) = std::env::var("TBIWAN_CHECK_EXPECTED_SHAPES") {
            let shapes = flattened.iter()
                .filter(|item| matches!(item.unrotated(), Item::Vector { .. })).count();
            assert_eq!(shapes, expected.parse::<usize>().unwrap());
        }
        if std::env::var_os("TBIWAN_CHECK_COMPLETE").is_some() {
            assert!(!document.import_warning, "{report}");
        }
        if std::env::var_os("TBIWAN_CHECK_ORIGINAL_IMAGES").is_some() {
            let source = std::fs::read(&path).unwrap();
            let files = bamboo_entries(&source).unwrap();
            let originals: Vec<_> = files.iter().filter(|(name, _)| name.ends_with(".png"))
                .filter_map(|(_, file)| bamboo_data(&source, file)).collect();
            let restored: Vec<_> = flattened.iter().filter_map(|item| match item {
                Item::Raster { image, placement: Some(_), .. } => Some(STANDARD.decode(image.as_bytes()).unwrap()),
                _ => None,
            }).collect();
            assert!(!restored.is_empty());
            assert_eq!(restored.len(), image_count);
            assert_eq!(preview_count, 0);
            for picture in &restored {
                assert!(originals.contains(picture));
            }
        } else if std::env::var_os("TBIWAN_CHECK_EDITABLE").is_some() {
            assert!(text_count > 0);
            assert!(image_count > 0);
        } else {
            assert!(preview_count > 0);
        }
        if let Some(output) = std::env::var_os("TBIWAN_CHECK_PNG") {
            let page = std::env::var("TBIWAN_CHECK_PNG_PAGE").ok().and_then(|value| value.parse::<usize>().ok()).unwrap_or(1);
            crate::render::Renderer::new().composite(&document.pages[page - 1], WIDTH)
                .save_png(Path::new(&output)).unwrap();
        }
        let directory = tempfile::tempdir().unwrap();
        let saved = directory.path().join("cours.tbiwan");
        crate::files::save(&saved, &document).unwrap();
        assert_eq!(crate::files::read(&saved).unwrap(), (document.clone(), true));
        if let Some(output) = std::env::var_os("TBIWAN_CHECK_FLIPCHART_SAVE") {
            let output = Path::new(&output);
            crate::files::save_flipchart(output, &document, &crate::render::Renderer::new()).unwrap();
            assert_eq!(crate::files::read(output).unwrap(), (document.clone(), true));
            let bytes = std::fs::read(output).unwrap();
            let reopened = open(&bytes, document.title.clone()).unwrap();
            assert_eq!(reopened.pages.len(), document.pages.len());
            assert_eq!(reopened.pages.iter().flat_map(|page| page.items.iter())
                .filter(|item| matches!(item, Item::Text { .. })).count(), text_count);
            assert!(reopened.pages.iter().flat_map(|page| page.items.iter())
                .filter(|item| matches!(item, Item::Raster { .. })).count() >= image_count);
        }
    }
}
