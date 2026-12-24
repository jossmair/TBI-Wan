use crate::document::Point;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind { Square, Ruler, Compass, Protractor }

impl Kind {
    pub fn from_tool(index: i32) -> Option<Self> {
        [Self::Square, Self::Ruler, Self::Compass, Self::Protractor]
            .get(index.checked_sub(9)? as usize).copied()
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Square => "Équerre", Self::Ruler => "Règle",
            Self::Compass => "Compas", Self::Protractor => "Rapporteur",
        }
    }
}

pub fn p(x: f32, y: f32) -> Point { Point { x, y } }

#[derive(Clone, Copy)]
pub struct Guide(pub Point, pub Point);

impl Guide {
    pub fn project(self, point: Point) -> Point {
        let Self(a, b) = self;
        let edge = b - a;
        let offset = point - a;
        let ratio = ((offset.x * edge.x + offset.y * edge.y) / (edge.x * edge.x + edge.y * edge.y))
            .clamp(0.0, 1.0);
        a.offset(p(edge.x * ratio, edge.y * ratio))
    }
}

#[derive(Clone, Copy)]
pub struct Instrument {
    pub kind: Kind,
    pub position: Point,
    pub angle: f32,
    pub radius: f32,
    pub scale: f32,
}

impl Instrument {
    pub fn new(kind: Kind, board: Point, index: usize) -> Self {
        let column = if index % 2 == 0 { 0.36 } else { 0.68 };
        let row = if index < 2 { 0.33 } else { 0.70 };
        Self { kind, position: p(board.x * column, board.y * row),
            angle: 0.0, radius: 113.0, scale: 1.0 }
    }

    pub fn size(self) -> Point {
        let size = self.base_size();
        p(size.x * self.scale, size.y * self.scale)
    }

    pub fn base_size(self) -> Point {
        match self.kind {
            Kind::Square => p(298.0, 158.0), Kind::Ruler => p(396.0, 61.0),
            Kind::Compass => p(self.radius + 32.0, 165.0), Kind::Protractor => p(316.0, 170.0),
        }
    }

    pub fn pivot(self) -> Point {
        let pivot = self.base_pivot();
        p(pivot.x * self.scale, pivot.y * self.scale)
    }

    fn base_pivot(self) -> Point {
        match self.kind {
            Kind::Square => p(149.0, 49.0), Kind::Ruler => p(198.0, 31.0),
            Kind::Compass => p(16.0, 152.0), Kind::Protractor => p(158.0, 156.0),
        }
    }

    pub fn at(self, local: Point) -> Point {
        let offset = local - self.base_pivot();
        self.position.offset(p(offset.x * self.scale, offset.y * self.scale)).rotate(self.position, self.angle)
    }

    pub fn controls(self) -> [Point; 7] {
        let size = self.base_size();
        let pivot = self.base_pivot();
        let (drag, rotate, close, adjust, circle, resize, trace) = match self.kind {
            Kind::Compass => {
                let hinge = p(16.0 + self.radius / 2.0, 51.0);
                (hinge, p(7.0, 117.0), p(hinge.x + 39.0, 23.0), p(26.0 + self.radius, 111.0),
                    p(hinge.x, 9.0), p(39.0 + self.radius, 73.0), p(16.0 + self.radius, 152.0))
            }
            Kind::Protractor => (p(pivot.x, 123.0), p(size.x - 26.0, 137.0), p(34.0, 123.0),
                pivot, pivot, p(size.x - 16.0, 166.0), pivot),
            Kind::Ruler => (pivot, p(size.x - 63.0, 31.0), p(33.0, 31.0),
                pivot, pivot, p(size.x - 12.0, 49.0), pivot),
            Kind::Square => (pivot, p(size.x - 43.0, 36.0), p(43.0, 36.0),
                pivot, pivot, p(pivot.x + 25.0, 129.0), pivot),
        };
        [drag, rotate, close, adjust, circle, resize, trace].map(|point| self.at(point))
    }

    pub fn hit(self, cursor: Point) -> bool {
        let offset = cursor.rotate(self.position, -self.angle) - self.position;
        let local = self.base_pivot().offset(p(offset.x / self.scale, offset.y / self.scale));
        match self.kind {
            Kind::Ruler => (4.0..=392.0).contains(&local.x) && (5.0..=56.0).contains(&local.y),
            Kind::Square => (8.0..=150.0).contains(&local.y)
                && (local.x - 149.0).abs() <= 150.0 - local.y,
            Kind::Protractor => local.y <= 158.0 && local.distance(p(158.0, 156.0)) <= 153.0,
            Kind::Compass => {
                let hinge = p(16.0 + self.radius / 2.0, 51.0);
                [Guide(p(16.0, 152.0), hinge), Guide(hinge, p(16.0 + self.radius, 152.0))]
                    .iter().any(|guide| guide.project(local).distance(local) <= 13.0)
            }
        }
    }

    pub fn guides(self) -> Vec<Guide> {
        let at = |x, y| self.at(p(x, y));
        match self.kind {
            Kind::Ruler => vec![Guide(at(8.0, 5.0), at(388.0, 5.0)), Guide(at(8.0, 56.0), at(388.0, 56.0))],
            Kind::Square => vec![Guide(at(7.0, 8.0), at(291.0, 8.0)), Guide(at(7.0, 8.0), at(149.0, 150.0)),
                Guide(at(291.0, 8.0), at(149.0, 150.0))],
            Kind::Protractor => vec![Guide(at(6.0, 156.0), at(310.0, 156.0))],
            Kind::Compass => vec![],
        }
    }
}
