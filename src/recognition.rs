use crate::document::{Item, Point, Shape};

pub fn shape(stroke: &Item) -> Option<Item> {
    let Item::Stroke { points, color, width, marker: false } = stroke else { return None };
    if points.len() < 5 { return None; }
    let (a,b) = (*points.first()?, *points.last()?);
    let size = points.iter().fold((a,a), |(min,max), p| (
        Point { x:min.x.min(p.x), y:min.y.min(p.y) }, Point { x:max.x.max(p.x), y:max.y.max(p.y) },
    ));
    let span = size.1 - size.0;
    let diagonal = span.x.hypot(span.y);
    if diagonal < 35.0 { return None; }
    let make = |shape, start, end| Item::Shape { shape, start, end, color: *color, width: *width, fill: None, hatch: Default::default() };
    if a.distance(b) > diagonal * 0.8 {
        let axis = b - a;
        if points.iter().all(|p| {
            let delta = *p - a;
            (delta.x * axis.y - delta.y * axis.x).abs() <= 0.04 * diagonal * a.distance(b)
        }) {
            return Some(make(Shape::Line, a, b));
        }
    }
    if a.distance(b) > diagonal * 0.17 || span.x.min(span.y) < 20.0 { return None; }
    let center = size.0.offset(Point { x: span.x / 2.0, y: span.y / 2.0 });
    let path_len: f32 = points.windows(2).map(|pair| pair[0].distance(pair[1])).sum();
    let rectangle = points.iter().filter(|p| {
        let x = (p.x - center.x).abs() / (span.x / 2.0);
        let y = (p.y - center.y).abs() / (span.y / 2.0);
        x.max(y) > 0.88
    }).count();
    if rectangle * 10 >= points.len() * 9 && (1.7..=2.35).contains(&(path_len / (span.x + span.y))) {
        return Some(make(Shape::Rectangle, size.0, size.1));
    }
    let oval = points.iter().filter(|p| {
        let delta = **p - center;
        let radius = (2.0 * delta.x / span.x).hypot(2.0 * delta.y / span.y);
        (0.78..=1.22).contains(&radius)
    }).count();
    if oval * 10 >= points.len() * 9 && (1.3..=1.9).contains(&(path_len / (span.x + span.y))) {
        return Some(make(Shape::Ellipse, size.0, size.1));
    }
    None
}
