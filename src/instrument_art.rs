use super::{Canvas, Renderer, View, paint, point};
use crate::instruments::{Instrument, Kind};
use std::sync::OnceLock;
use tiny_skia::{FillRule, FilterQuality, IntRect, Path, PathBuilder, Pixmap, PixmapPaint, Rect, Transform};

const EDGE: [u8; 3] = [60, 81, 101];
const MARK: [u8; 3] = [40, 62, 82];

impl Renderer {
    pub fn instrument_art(&self, instrument: Instrument, density: f32) -> Pixmap {
        self.render_instrument(instrument, density, false)
    }

    pub fn instrument_art_during_drag(&self, instrument: Instrument, density: f32) -> Pixmap {
        self.render_instrument(instrument, density, true)
    }

    fn render_instrument(&self, instrument: Instrument, density: f32, dragging: bool) -> Pixmap {
        let size = instrument.base_size();
        let minimum = if instrument.kind == Kind::Compass && !dragging { 6.55 } else { 0.65 };
        let maximum = if instrument.kind == Kind::Compass && !dragging { 8.0 } else { 5.0 };
        let density = (density * instrument.scale).clamp(minimum, maximum);
        let resolution = ((size.x * density).ceil() as u32, (size.y * density).ceil() as u32);
        let mut canvas = Canvas::new(View::new(point(0.0, 0.0), size, density, resolution));
        match instrument.kind {
            Kind::Ruler => self.draw_ruler(&mut canvas),
            Kind::Square => self.draw_square(&mut canvas),
            Kind::Protractor => self.draw_protractor(&mut canvas),
            Kind::Compass => self.draw_compass(&mut canvas, instrument.radius),
        }
        canvas.pixmap
    }

    fn draw_ruler(&self, canvas: &mut Canvas) {
        let frame = PathBuilder::from_rect(Rect::from_ltrb(8.0, 5.0, 388.0, 56.0).unwrap());
        acrylic(canvas, frame);
        canvas.line(point(8.0, 18.0), point(388.0, 18.0), [151, 185, 204], 0.64);
        canvas.line(point(8.0, 45.0), point(388.0, 45.0), [151, 185, 204], 0.64);
        for i in 0..=90 {
            let x = 18.0 + i as f32 * 4.0;
            let height = graduation(i);
            canvas.line(point(x, 6.0), point(x, 6.0 + height), MARK, 1.0);
            canvas.line(point(x, 55.0), point(x, 55.0 - height * 0.68), MARK, 0.8);
            if i % 5 == 0 { self.text(canvas, point(x - 3.0, 20.0), &(i / 5).to_string(), MARK, 10.0); }
        }
    }

    fn draw_square(&self, canvas: &mut Canvas) {
        let corners = [point(7.0, 8.0), point(291.0, 8.0), point(149.0, 150.0)];
        acrylic(canvas, polygon(&corners));
        for &end in &[corners[0], corners[1]] {
            let reverse = end.x > 149.0;
            let edge = corners[2] - end;
            for i in 2..37 {
                let t = i as f32 / 38.0;
                let at = end.offset(point(edge.x * t, edge.y * t));
                let length = graduation(i) * 0.72;
                let dir = if reverse { -1.0 } else { 1.0 };
                canvas.line(at, at.offset(point(dir * length, -length)), MARK, 0.9);
            }
        }
        for i in 0..=60 {
            let x = 29.0 + i as f32 * 4.0;
            canvas.line(point(x, 9.0), point(x, 9.0 + graduation(i) * 0.8), MARK, 0.9);
            if i % 10 == 0 { self.text(canvas, point(x - 3.0, 21.0), &(i / 5).to_string(), MARK, 9.0); }
        }
        let inner = [point(93.0, 42.0), point(205.0, 42.0), point(149.0, 98.0), point(93.0, 42.0)];
        canvas.polyline(&inner, paint([87, 136, 168], 135), 0.85);
        canvas.line(point(149.0, 76.0), point(149.0, 136.0), [88, 125, 154], 0.9);
        self.text(canvas, point(133.0, 109.0), "90°", MARK, 12.0);
        self.text(canvas, point(61.0, 34.0), "45°", MARK, 11.0);
        self.text(canvas, point(215.0, 34.0), "45°", MARK, 11.0);
    }

    fn draw_protractor(&self, canvas: &mut Canvas) {
        let center = point(158.0, 156.0);
        let at = |angle: i32, radius: f32| {
            let angle = (angle as f32).to_radians();
            center.offset(point(angle.cos() * radius, -angle.sin() * radius))
        };
        let rim: Vec<_> = (0..=180).map(|degree| at(degree, 152.0)).collect();
        acrylic(canvas, polygon(&rim));
        for (radius, alpha) in [(142.0, 140), (117.0, 64)] {
            let ring: Vec<_> = (0..=180).step_by(2).map(|degree| at(degree, radius)).collect();
            canvas.polyline(&ring, paint([91, 147, 177], alpha), 0.66);
        }
        for angle in 0..=180 {
            let major = angle % 10 == 0;
            let size = if major { 13.0 } else if angle % 5 == 0 { 8.0 } else { 4.7 };
            canvas.polyline(&[at(angle, 151.0), at(angle, 151.0 - size)], paint(MARK, if major { 230 } else { 150 }),
                if major { 0.95 } else { 0.55 });
            if major {
                let at = |r| if angle == 0 || angle == 180 {
                    point(at(angle, r).x, center.y - 8.0)
                } else { at(angle, r) };
                let outer = angle.to_string();
                let inner = (180 - angle).to_string();
                let a = at(129.0);
                let b = at(107.0);
                self.text(canvas, point(a.x - self.text_width(&outer, 9.5) * 0.5, a.y - 6.0), &outer, MARK, 9.5);
                self.text(canvas, point(b.x - self.text_width(&inner, 8.2) * 0.5, b.y - 5.0), &inner, [55, 119, 147], 8.2);
            }
            if angle % 15 == 0 {
                canvas.polyline(&[at(angle, 31.0), at(angle, 94.0)], paint([71, 132, 162], 95), 0.62);
            }
        }
        let inner: Vec<_> = (0..=180).step_by(2).map(|angle| at(angle, 30.0)).collect();
        canvas.polyline(&inner, paint(EDGE, 220), 0.9);
        canvas.line(point(148.0, center.y), point(168.0, center.y), MARK, 1.2);
        canvas.line(point(center.x, 145.0), center, MARK, 1.2);
    }

    fn draw_compass(&self, canvas: &mut Canvas, radius: f32) {
        static PARTS: OnceLock<[Pixmap; 3]> = OnceLock::new();
        let [head, needle, lead] = PARTS.get_or_init(|| {
            let atlas = Pixmap::decode_png(include_bytes!("../assets/icons/academy/compass-parts-v28.png"))
                .expect("planche du compas");
            [(202, 158, 314, 463), (1038, 10, 98, 702), (1750, 10, 100, 704)]
                .map(|(x, y, w, h)| atlas.clone_rect(IntRect::from_xywh(x, y, w, h).unwrap()).expect("pièce du compas"))
        });
        let hinge_x = 16.0 + radius * 0.5;
        let ink = PixmapPaint { quality: FilterQuality::Bicubic, ..Default::default() };
        for (leg, top_x, tail_x) in [
            (needle, hinge_x - 4.0, 16.0),
            (lead, hinge_x + 4.0, 16.0 + radius),
        ] {
            let source_height = leg.height() as f32;
            let source_width = leg.width() as f32;
            let shear = (tail_x - top_x) / source_height;
            let pose = Transform::from_row(13.5 / source_width, 0.0, shear, 96.0 / source_height,
                top_x - 6.75, 56.0);
            canvas.pixmap.draw_pixmap(0, 0, leg.as_ref(), &ink, pose.post_concat(canvas.transform()), None);
        }
        let pose = Transform::from_row(31.0 / head.width() as f32, 0.0, 0.0,
            46.0 / head.height() as f32, hinge_x - 15.5, 21.0);
        canvas.pixmap.draw_pixmap(0, 0, head.as_ref(), &ink, pose.post_concat(canvas.transform()), None);
    }
}

fn graduation(i: i32) -> f32 {
    if i % 5 == 0 { 14.0 } else if i % 5 == 2 || i % 5 == 3 { 7.0 } else { 5.0 }
}

fn polygon(points: &[crate::document::Point]) -> Path {
    let mut path = PathBuilder::new();
    path.move_to(points[0].x, points[0].y);
    for p in &points[1..] { path.line_to(p.x, p.y); }
    path.close();
    path.finish().unwrap()
}

fn acrylic(canvas: &mut Canvas, path: Path) {
    canvas.pixmap.fill_path(&path, &paint([138, 197, 226], 35), FillRule::Winding, canvas.transform(), None);
    canvas.stroke(Some(path.clone()), paint([172, 213, 234], 135), 2.45);
    canvas.stroke(Some(path), paint(EDGE, 222), 0.86);
}
