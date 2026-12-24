use crate::{
    document::{ImportedTextStyle, Item, Point, TextAlignment, VectorStyle},
    render::Renderer,
};

pub fn cell_at(item: &Item, point: Point) -> Option<(u16, &str, [Point; 2])> {
    match item {
        Item::Rotated { item, center, radians } => {
            let (cell, text, bounds) = cell_at(item, point.rotate(*center, -*radians))?;
            Some((cell, text, crate::document::rotate_bounds(bounds, *center, *radians)))
        }
        Item::Table { start, end, rows, columns, cells, .. } => {
            let span = *end - *start;
            let position = point - *start;
            if position.x < 0.0 || position.y < 0.0 || position.x >= span.x || position.y >= span.y { return None; }
            let size = Point { x: span.x / f32::from(*columns), y: span.y / f32::from(*rows) };
            let column = (position.x / size.x).floor().min(f32::from(*columns) - 1.0) as u16;
            let row = (position.y / size.y).floor().min(f32::from(*rows) - 1.0) as u16;
            let cell = row * u16::from(*columns) + column;
            let a = start.offset(Point { x: f32::from(column) * size.x, y: f32::from(row) * size.y });
            Some((cell, cells.get(&cell).map_or("", String::as_str), [a, a.offset(size)]))
        }
        _ => None,
    }
}

pub fn objects(item: &Item, renderer: &Renderer) -> Vec<Item> {
    let Item::Table { start, end, rows, columns, color, width, cells } = item else { return Vec::new() };
    if *rows == 0 || *columns == 0 { return Vec::new(); }
    let at = |x, y| Point { x, y };
    let mut points = vec![*start, at(end.x,start.y), *end, at(start.x,end.y), *start];
    let mut breaks = Vec::new();
    let span = *end - *start;
    let size = at(span.x / f32::from(*columns), span.y / f32::from(*rows));
    for row in 1..*rows {
        let y = start.y + size.y * f32::from(row);
        breaks.push(points.len());
        points.extend([at(start.x,y), at(end.x,y)]);
    }
    for column in 1..*columns {
        let x = start.x + size.x * f32::from(column);
        breaks.push(points.len());
        points.extend([at(x,start.y), at(x,end.y)]);
    }
    let [r,g,b] = *color;
    let mut objects = vec![Item::Vector { points, stroke: [r,g,b,255], width: *width, fill: [0; 4],
        outline: VectorStyle { breaks, ..Default::default() } }];
    let inset = (size.x.min(size.y) * 0.10).clamp(0.5, 6.0);
    let room = at((size.x - inset * 2.0).max(1.0), (size.y - inset * 2.0).max(1.0));
    for (&cell, text) in cells {
        if text.is_empty() || cell >= u16::from(*rows) * u16::from(*columns) { continue; }
        let column = cell % u16::from(*columns);
        let row = cell / u16::from(*columns);
        let at = start.offset(at(f32::from(column) * size.x + inset, f32::from(row) * size.y + inset));
        let baseline = (room.y / (text.lines().count().max(1) as f32 * 1.25)).min(32.0);
        let longest = text.lines().map(|line| renderer.text_width(line, baseline)).fold(1.0_f32, f32::max);
        let font_size = (baseline * (room.x / longest).min(1.0)).max(1.0);
        let position = at.offset(Point { x: 0.0, y: ((room.y - font_size * 1.25 * text.lines().count().max(1) as f32) / 2.0).max(0.0) });
        let style = ImportedTextStyle { width: room.x, height: room.y, bold: false, family: "Segoe UI".into(),
            italic: false, underline: false, alignment: TextAlignment::Center, equation: false, spans: Vec::new(), native_layout: None };
        objects.push(Item::Text { position, text: text.clone(), color: *color, size: font_size, style: Some(style) });
    }
    objects
}

/// Previous versions stored the table tool's grid as a closed outline plus ordered row and column separators.
pub fn from_legacy(item: &Item) -> Option<Item> {
    if let Item::Rotated { item, center, radians } = item {
        let mut table = from_legacy(item)?;
        table.rotate_by(*center, *radians);
        return Some(table);
    }
    let Item::Vector { points, stroke: [r,g,blue,255], width, fill: [0,0,0,0], outline } = item else { return None };
    if outline.breaks.is_empty() || outline.pen != 1 || outline.hatch != crate::document::Hatch::Solid { return None; }
    let mut parts = outline.contours(points);
    let [a, top_right, b, bottom_left, closed] = parts.next()? else { return None };
    if a != closed || b.x <= a.x || b.y <= a.y || top_right.x != b.x || top_right.y != a.y
        || bottom_left.x != a.x || bottom_left.y != b.y { return None; }
    let mut rows = vec![a.y];
    let mut columns = vec![a.x];
    for part in parts {
        let [start,end] = part else { return None };
        if start.x == a.x && end.x == b.x && start.y == end.y && columns.len() == 1 { rows.push(start.y); }
        else if start.y == a.y && end.y == b.y && start.x == end.x { columns.push(start.x); }
        else { return None; }
    }
    let count = |positions: &[f32], end: f32| -> Option<u8> {
        let count = u8::try_from(positions.len()).ok()?;
        if !(1..=24).contains(&count) { return None; }
        let step = (end - positions[0]) / f32::from(count);
        positions.iter().enumerate().all(|(i, &at)| (at - (positions[0] + i as f32 * step)).abs() < 0.02).then_some(count)
    };
    Some(Item::Table { start: *a, end: *b, rows: count(&rows,b.y)?, columns: count(&columns,b.x)?, color: [*r,*g,*blue],
        width: *width, cells: Default::default() })
}
