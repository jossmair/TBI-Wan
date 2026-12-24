use super::{Archive, Document, EDITABLE_COPY, ENTRY_LIMIT, MAX_ENTRIES, NODE_TREE, ORIGINAL_COPY, Page, Renderer, Writer,
    bamboo_data_with_limit, bamboo_entries, finish, number, open_saved, original_bytes, string};
use crate::document::{Background, Point};
use crate::flipchart::{BambooEntry, bamboo};
use crate::flipchart::{BAMBOO, Input, u16_at};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

pub(super) fn attempt(document: &Document, renderer: &Renderer, source: &[u8]) -> Option<Result<Vec<u8>, String>> {
    let entries = bamboo_entries(source)?;
    let (index_name, index, tree) = entries.iter().filter(|(name, _)| name.ends_with(".in")).find_map(|(name, entry)| {
        let index = bamboo_data_with_limit(source, entry, ENTRY_LIMIT)?;
        let tree = Index::read(&index)?;
        Some((name, index, tree))
    })?;
    let baseline = open_saved(source).ok().flatten().or_else(|| super::super::open(source, document.title.clone()).ok())?;
    if tree.pages.len() != baseline.pages.len() { return None; }
    let previous: HashMap<_,_> = tree.pages.iter().enumerate().map(|(i, part)| (part.id, i)).collect();
    if previous.len() != tree.pages.len() { return None; }
    let mut used = HashSet::new();
    let matches: Vec<_> = document.pages.iter().map(|page| {
        let i = match page.flipchart_origin {
            Some(id) => previous.get(&id).copied(),
            None => {
                let mut candidates = baseline.pages.iter().enumerate().filter(|(_, other)| same_page(page, other));
                let (i, _) = candidates.next()?;
                candidates.next().is_none().then_some(i)
            }
        }?;
        if used.contains(&i) { return None; }
        let other = &baseline.pages[i];
        let overlay = if same_page(other, page) { None }
            else { Some(prepare_overlay(source, &entries, &tree.pages[i], other, page, renderer)?) };
        used.insert(i);
        Some((i, overlay))
    }).collect();
    if used.is_empty() { return None; }

    let metadata_name = format!("{}.io", tree.document);
    let metadata_entry = entries.get(&metadata_name)?;
    let metadata = bamboo_data_with_limit(source, metadata_entry, ENTRY_LIMIT)?;
    if !metadata.starts_with(BAMBOO) || u16_at(&metadata, 13)? != 1 { return None; }
    let root = fields(&metadata, 12)?;
    let mut patches = vec![(12, string(&document.title))];
    let floor = root.get(&8).and_then(|field| read_number(&metadata[field.value.clone()], 2));
    let adds_pages = matches.iter().any(|entry| !matches!(entry, Some((_, None))));
    let next_id = if adds_pages {
        let max_entry = entries.keys().filter_map(|name| name.split('.').next()?.parse::<u32>().ok()).max()?;
        floor?.max(max_entry.checked_add(1)?).checked_add(1)?.max(102)
    } else { 102 };
    if next_id > u32::MAX - 10_000_000 { return None; }
    let mut writer = Writer { archive: Archive::new(), next_id, images: HashMap::new(), resources: BTreeMap::new() };
    let mut new_index = index[..tree.first_child].to_vec();
    let mut snapshot = document.clone();
    let mut replaced = HashSet::new();
    for (number, (page, kept)) in document.pages.iter().zip(matches).enumerate() {
        let start = new_index.len();
        if let Some((i, overlay)) = kept {
            let part = &tree.pages[i];
            if let Some(overlay) = overlay {
                if let Err(error) = append_objects(&mut writer, renderer, page, part.id, overlay) { return Some(Err(error)); }
                replaced.insert(format!("{}.fpg", part.id));
                replaced.insert(format!("{}.thm", part.id));
            }
            new_index.extend(&index[part.range.clone()]);
            snapshot.pages[number].flipchart_origin = Some(part.id);
        } else {
            if let Err(error) = writer.page(renderer, page, number + 1, &mut new_index) { return Some(Err(error)); }
            snapshot.pages[number].flipchart_origin = read_number(&new_index, start + 1);
        }
    }
    new_index.extend(&index[tree.last_child..]);
    if adds_pages {
        let original_catalog = &metadata[root.get(&7)?.value.clone()];
        let catalog = merge_catalog(original_catalog, &writer.resource_catalog())?;
        patches.push((7, catalog));
        patches.push((8, number(3, writer.next_id)));
    }
    let metadata = patch(&metadata, &root, patches)?;
    Some((|| {
        let mut order: Vec<_> = entries.iter().collect();
        order.sort_unstable_by_key(|(_, entry)| entry.record_start);
        let first = order.first().ok_or("Archive Flipchart vide.")?.1.record_start;
        let mut archive = Archive { data: source[..first].to_vec(), entries: 0 };
        let mut expected = first;
        for (name, entry) in order {
            if entry.record_start != expected { return Err("L’archive contient des entrées en double.".into()); }
            expected = entry.range.end;
            if name == ORIGINAL_COPY || name == EDITABLE_COPY || replaced.contains(name) { continue; }
            if name == index_name { archive.entry(name, &new_index)?; }
            else if name == &metadata_name { archive.entry(name, &metadata)?; }
            else {
                archive.data.extend_from_slice(&source[entry.record_start..entry.range.end]);
                archive.entries += 1;
            }
        }
        if archive.entries + writer.archive.entries + 2 > MAX_ENTRIES {
            return Err("Le Flipchart contient trop de ressources.".into());
        }
        archive.data.extend(&writer.archive.data[Archive::new().data.len()..]);
        archive.entries += writer.archive.entries;
        archive.entry(ORIGINAL_COPY, original_bytes(source))?;
        let exact = serde_json::to_vec(&snapshot).map_err(|error| error.to_string())?;
        finish(archive, exact)
    })())
}

fn same_page(a: &Page, b: &Page) -> bool {
    a.background == b.background && a.source_extent == b.source_extent && a.image == b.image
        && a.pdf_page == b.pdf_page && a.items == b.items
}

struct Index {
    document: u32,
    pages: Vec<Branch>,
    first_child: usize,
    last_child: usize,
}

struct Branch {
    id: u32,
    range: std::ops::Range<usize>,
}

impl Index {
    fn read(data: &[u8]) -> Option<Self> {
        if !data.starts_with(NODE_TREE) || u16_at(data, 8)? != 1 { return None; }
        let mut stream = Input { data, at: 12 };
        if stream.byte()? != b'N' { return None; }
        stream.u32()?;
        if stream.u16()? != 1 { return None; }
        let document = stream.u32()?;
        let first_child = stream.at;
        let mut pages = Vec::new();
        loop {
            let start = stream.at;
            match stream.byte()? {
                b'n' => return Some(Self { document, pages, first_child, last_child: start }),
                b'N' => {
                    let id = stream.u32()?;
                    if stream.u16()? != 2 { return None; }
                    stream.u32()?;
                    let mut depth = 1u32;
                    while depth > 0 {
                        match stream.byte()? {
                            b'N' => { stream.take(10)?; depth += 1; }
                            b'n' => depth -= 1,
                            b'S' => { stream.u32()?; if stream.byte()? != b's' { return None; } }
                            _ => return None,
                        }
                    }
                    pages.push(Branch { id, range: start..stream.at });
                }
                _ => return None,
            }
        }
    }
}

struct Field {
    length_offset: usize,
    value: std::ops::Range<usize>,
}

fn fields(data: &[u8], offset: usize) -> Option<BTreeMap<u16, Field>> {
    let mut stream = Input { data, at: offset };
    if stream.byte()? != b'O' { return None; }
    stream.take(6)?;
    let mut lengths = VecDeque::new();
    let mut result = BTreeMap::new();
    loop {
        match stream.byte()? {
            b'o' => return lengths.is_empty().then_some(result),
            b'M' => {
                let count = stream.u32()? as usize;
                if count > 512 || lengths.len() + count > 512 { return None; }
                for _ in 0..count {
                    let offset = stream.at;
                    lengths.push_back((offset, stream.u32()? as usize));
                }
                if stream.byte()? != b'm' { return None; }
            }
            tag @ (b'P' | b'U') => {
                let (length_offset, length) = lengths.pop_front()?;
                let start = stream.at;
                let data = stream.take(length.checked_sub(2)?)?;
                let end = stream.at;
                if stream.byte()? != tag.to_ascii_lowercase() { return None; }
                if tag == b'P' {
                    let key = u16_at(data, 0)?;
                    if result.insert(key, Field { length_offset, value: (start + 2)..end }).is_some() { return None; }
                }
            }
            b'R' => { stream.u32()?; if stream.byte()? != b'r' { return None; } }
            b'C' => {
                stream.take(8)?;
                if stream.data.get(stream.at) != Some(&b'c') { stream.take(6)?; }
                if stream.byte()? != b'c' { return None; }
            }
            _ => return None,
        }
    }
}

fn patch(data: &[u8], fields: &BTreeMap<u16, Field>, replacements: Vec<(u16, Vec<u8>)>) -> Option<Vec<u8>> {
    let mut pieces = Vec::with_capacity(replacements.len() * 2);
    for (key, value) in replacements {
        let field = fields.get(&key)?;
        pieces.push((field.length_offset..field.length_offset + 4, u32::try_from(value.len() + 4).ok()?.to_le_bytes().to_vec()));
        pieces.push((field.value.clone(), value));
    }
    pieces.sort_unstable_by_key(|(range, _)| range.start);
    let mut output = Vec::with_capacity(data.len());
    let mut offset = 0;
    for (range, value) in pieces {
        output.extend(data.get(offset..range.start)?);
        output.extend(value);
        offset = range.end;
    }
    output.extend(data.get(offset..)?);
    Some(output)
}

fn merge_catalog(original: &[u8], additional: &[u8]) -> Option<Vec<u8>> {
    let destination = fields(original, 4)?;
    let source = fields(additional, 4)?;
    let mut replacements = Vec::new();
    for (key, field) in source {
        if !(5..=11).contains(&key) { continue; }
        let new = &additional[field.value];
        let count = read_number(new, 4)?;
        if count == 0 { continue; }
        let old = &original[destination.get(&key)?.value.clone()];
        if old.get(..4)? != new.get(..4)? { return None; }
        let mut data = old.to_vec();
        let count = read_number(old, 4)?.checked_add(count)?;
        data[4..8].copy_from_slice(&count.to_le_bytes());
        data.extend(new.get(8..)?);
        replacements.push((key, data));
    }
    patch(original, &destination, replacements)
}

fn read_number(data: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_le_bytes(data.get(offset..offset + 4)?.try_into().ok()?))
}

struct Overlay {
    page: Page,
    source: Vec<u8>,
    index: Vec<u8>,
    index_name: String,
    layer: i32,
    order: f32,
}

fn prepare_overlay(source: &[u8], entries: &BTreeMap<String, BambooEntry>, branch: &Branch, before: &Page,
                   after: &Page, renderer: &Renderer) -> Option<Overlay> {
    if before.background != after.background || before.source_extent != after.source_extent
        || before.image != after.image || before.pdf_page != after.pdf_page
        || after.items.len() <= before.items.len() || !after.items.starts_with(&before.items) {
        return None;
    }
    let [min, max] = before.source_extent?;
    let data = bamboo_data_with_limit(source, entries.get(&format!("{}.fpg", branch.id))?, ENTRY_LIMIT)?;
    let prefix = format!("{}.in", branch.id);
    let inner = bamboo_entries(&data)?;
    let index = bamboo_data_with_limit(&data, inner.get(&prefix)?, ENTRY_LIMIT)?;
    let mut scan = Input { data: &index, at: 12 };
    if !index.starts_with(NODE_TREE) || scan.byte()? != b'N' || scan.u32()? != branch.id || scan.u16()? != 2 || index.last() != Some(&b'n') {
        return None;
    }
    let object = scan.u32()?;
    let ([w, h], layer, order) = bamboo::overlay_order(&data, object)?;
    let scale = w / (max.x - min.x);
    if ((max.y - min.y) * scale - h).abs() > 0.1 { return None; }
    let mut page = Page::new(Background::White);
    page.source_extent = Some([Point::default(), Point { x: w, y: h }]);
    page.items_mut().extend(after.items[before.items.len()..].iter().cloned().map(|mut item| {
        item.translate(Point { x: -min.x, y: -min.y });
        item.resize(Point::default(), Point { x: scale, y: scale });
        item
    }));
    if renderer.page_bounds(&page) != page.source_extent? { return None; }
    Some(Overlay { page, source: data, index, index_name: prefix, layer, order })
}

fn append_objects(writer: &mut Writer, renderer: &Renderer, page: &Page, id: u32, mut overlay: Overlay) -> Result<(), String> {
    let written = writer.page_objects(renderer, &overlay.page, 0, overlay.order)?;
    let entries = bamboo_entries(&overlay.source).ok_or("Archive de page Flipchart illisible.")?;
    let mut original: Vec<_> = entries.iter().collect();
    original.sort_unstable_by_key(|(_, entry)| entry.record_start);
    let first = original.first().ok_or("Archive de page Flipchart vide.")?.1.record_start;
    let mut output = Archive { data: overlay.source[..first].to_vec(), entries: 0 };
    overlay.index.pop();
    overlay.index.extend(written.drawings);
    overlay.index.push(b'n');
    for (name, entry) in original {
        if name == &overlay.index_name { output.entry(name, &overlay.index)?; }
        else {
            output.data.extend_from_slice(&overlay.source[entry.record_start..entry.range.end]);
            output.entries += 1;
        }
    }
    let generated = bamboo_entries(&written.archive.data).ok_or("Objets Flipchart générés illisibles.")?;
    for (name, entry) in generated {
        if !name.ends_with(".io") || name == format!("{}.io", written.object) || name == format!("{}.io", written.background) { continue; }
        if entries.contains_key(&name) { return Err("Deux objets Flipchart ont le même identifiant.".into()); }
        let mut data = bamboo_data_with_limit(&written.archive.data, &entry, ENTRY_LIMIT).ok_or("Objet Flipchart généré illisible.")?;
        if overlay.layer != 1 {
            let item = fields(&data, 12).ok_or("Calque Flipchart généré illisible.")?;
            data = patch(&data, &item, vec![(8, number(2, overlay.layer as u32))]).ok_or("Le calque Flipchart n’a pas pu être écrit.")?;
        }
        output.entry(&name, &data)?;
    }
    writer.archive.entry(&format!("{id}.fpg"), &output.data)?;
    writer.thumbnail(renderer, page, id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{document::{Item, Shape, Hatch}, flipchart::{bamboo_data, bamboo_order}};

    #[test]
    #[ignore = "utilise un cours ActivInspire de contrôle"]
    fn saved_annotations_keep_native_objects_and_reordered_pages() {
        let input = std::env::var_os("TBIWAN_CHECK_FLIPCHART").unwrap();
        let data = std::fs::read(input).unwrap();
        let original = crate::flipchart::open(&data, "Source".into()).unwrap();
        let originals = bamboo_entries(&data).unwrap();
        let renderer = Renderer::new();
        let mut edited = original.clone();
        let id = edited.pages[0].flipchart_origin.unwrap();
        let unchanged = edited.pages[1].flipchart_origin.unwrap();
        let [a,b] = edited.pages[0].source_extent.unwrap();
        let delta = b - a;
        edited.pages[0].items_mut().push(Item::Shape {
            shape: Shape::Line, start: a.offset(Point {x:delta.x * 0.1, y:delta.y * 0.1}),
            end: a.offset(Point {x:delta.x * 0.25, y:delta.y * 0.2}),
            color: [15, 30, 70], width: 3.0, fill: None, hatch: Hatch::Solid,
        });
        edited.pages.swap(0, 1);
        edited.pages.insert(1, Page::new(Background::White));
        edited.title = "Contrôle des objets natifs".into();
        let result = super::super::write_with_original(&edited, &renderer, Some(&data)).unwrap();
        assert_eq!(original_bytes(&result), data);
        let entries = bamboo_entries(&result).unwrap();
        let index = entries.iter().filter(|(name, _)| name.ends_with(".in")).find_map(|(_, entry)| bamboo_order(&bamboo_data(&result, entry)?)).unwrap();
        assert_eq!(index[0], unchanged);
        assert_eq!(index[2], id);
        let unchanged_name = format!("{unchanged}.fpg");
        assert_eq!(bamboo_data(&result, &entries[&unchanged_name]), bamboo_data(&data, &originals[&unchanged_name]));
        let before = bamboo_data(&data, &originals[&format!("{id}.fpg")]).unwrap();
        let after = bamboo_data(&result, &entries[&format!("{id}.fpg")]).unwrap();
        let archive = bamboo_entries(&after).unwrap();
        for (name, entry) in bamboo_entries(&before).unwrap() {
            if name.ends_with(".in") { continue; }
            assert_eq!(bamboo_data(&before, &entry), bamboo_data(&after, &archive[&name]), "{name}");
        }
        let rebuilt = crate::flipchart::open(&result, "Native".into()).unwrap();
        assert_eq!(rebuilt.pages.len(), edited.pages.len());
        assert_eq!(rebuilt.pages[2].items.len(), original.pages[0].items.len() + 1);
        let saved = open_saved(&result).unwrap().unwrap();
        assert_eq!(saved.pages[2].items, edited.pages[2].items);
        if let Some(output) = std::env::var_os("TBIWAN_CHECK_FLIPCHART_OUTPUT") {
            std::fs::write(output, result).unwrap();
        }
    }
}
