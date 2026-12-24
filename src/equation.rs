use crate::document::Point;

pub struct Glyph {
    pub at: Point,
    pub size: f32,
    pub text: String,
    pub italic: bool,
}

pub struct Layout {
    pub glyphs: Vec<Glyph>,
    pub rules: Vec<[Point; 2]>,
    pub width: f32,
    pub height: f32,
    baseline: f32,
}

fn point(x: f32, y: f32) -> Point { Point { x, y } }

impl Layout {
    fn new(width: f32, height: f32, baseline: f32) -> Self {
        Self { glyphs: Vec::new(), rules: Vec::new(), width, height, baseline }
    }

    fn append(&mut self, other: Self, x: f32, y: f32) {
        let shift = |p: Point| point(p.x + x, p.y + y);
        self.glyphs.extend(other.glyphs.into_iter().map(|glyph| Glyph { at: shift(glyph.at), ..glyph }));
        self.rules.extend(other.rules.into_iter().map(|line| line.map(shift)));
    }

    fn next(mut self, other: Self) -> Self {
        let baseline = self.baseline.max(other.baseline);
        let height = (self.height + baseline - self.baseline).max(other.height + baseline - other.baseline);
        let x = self.width;
        if self.baseline != baseline {
            let mut result = Self::new(self.width, height, baseline);
            let shift = baseline - self.baseline;
            result.append(self, 0.0, shift);
            self = result;
        }
        let y = baseline - other.baseline;
        self.width += other.width;
        self.height = height;
        self.append(other, x, y);
        self
    }
}

pub fn layout(text: &str, size: f32, measure: impl Fn(&str, f32, bool) -> f32) -> Layout {
    Parser { input: text.chars().take(1200).collect(), at: 0, measure }.sequence(size, 0)
}

struct Parser<F> {
    input: Vec<char>,
    at: usize,
    measure: F,
}

impl<F: Fn(&str, f32, bool) -> f32> Parser<F> {
    fn peek(&self) -> Option<char> { self.input.get(self.at).copied() }

    fn glyph(&self, text: String, size: f32) -> Layout {
        let italic = text.chars().count() == 1 && text.chars().all(char::is_alphabetic);
        let operator = matches!(text.as_str(), "+" | "−" | "=" | "×" | "÷" | "±" | "≤" | "≥" | "≠" | "≈");
        let inset = if operator { size * 0.12 } else { 0.0 };
        let width = (self.measure)(&text, size, italic) + 2.0 * inset;
        let mut layout = Layout::new(width, 1.15 * size, 0.9 * size);
        layout.glyphs.push(Glyph { at: point(inset, 0.0), size, text, italic });
        layout
    }

    fn sequence(&mut self, size: f32, depth: usize) -> Layout {
        let mut row = Layout::new(0.0, 1.15 * size, 0.9 * size);
        while let Some(c) = self.peek() {
            if c == '}' {
                if depth > 0 { break; }
                self.at += 1;
                continue;
            }
            if c.is_whitespace() {
                self.at += 1;
                continue;
            }
            row = row.next(self.atom(size, depth));
        }
        row
    }

    fn atom(&mut self, size: f32, depth: usize) -> Layout {
        let Some(ch) = self.peek() else { return self.glyph("□".into(), size); };
        if ch == '}' { return self.glyph("□".into(), size); }
        self.at += 1;
        let mut base = match ch {
            '{' if depth < 10 => {
                let group = self.sequence(size, depth + 1);
                if self.peek() == Some('}') { self.at += 1; }
                group
            }
            '\\' if depth < 10 => {
                let start = self.at;
                while self.peek().is_some_and(|c| c.is_ascii_alphabetic()) { self.at += 1; }
                let command = self.input[start..self.at].iter().collect::<String>();
                match command.as_str() {
                    "frac" => {
                        let top = self.atom(size * 0.78, depth + 1);
                        let bottom = self.atom(size * 0.78, depth + 1);
                        let width = top.width.max(bottom.width) + size * 0.34;
                        let bar = top.height + size * 0.12;
                        let x_top = (width - top.width) / 2.0;
                        let x_bottom = (width - bottom.width) / 2.0;
                        let mut out = Layout::new(width, bar + size * 0.12 + bottom.height, bar + size * 0.28);
                        out.rules.push([point(size * 0.08, bar), point(width - size * 0.08, bar)]);
                        out.append(top, x_top, 0.0);
                        out.append(bottom, x_bottom, bar + size * 0.12);
                        out
                    }
                    "sqrt" => {
                        let inner = self.atom(size, depth + 1);
                        let radical = self.glyph("√".into(), inner.height.max(size));
                        let offset = radical.width * 0.85;
                        let mut out = Layout::new(offset + inner.width, (inner.height + 0.16 * size).max(radical.height), inner.baseline + 0.16 * size);
                        out.rules.push([point(offset, size * 0.12), point(out.width, size * 0.12)]);
                        out.append(radical, 0.0, 0.0);
                        out.append(inner, offset, size * 0.16);
                        out
                    }
                    "" => self.glyph(ch.to_string(), size),
                    _ => self.glyph(format!("\\{command}"), size),
                }
            }
            '-' => self.glyph("−".into(), size),
            _ => self.glyph(ch.to_string(), size),
        };
        while depth < 10 && matches!(self.peek(), Some('^' | '_')) {
            let over = self.peek() == Some('^');
            self.at += 1;
            let script = self.atom(size * 0.68, depth + 1);
            let x = base.width;
            let y = if over { base.baseline - size * 0.65 - script.baseline } else { base.baseline - size * 0.08 };
            let inset = (-y).max(0.0);
            let mut combined = Layout::new(base.width + script.width, (base.height + inset).max(y + inset + script.height), base.baseline + inset);
            combined.append(base, 0.0, inset);
            combined.append(script, x, y + inset);
            base = combined;
        }
        base
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn fraction_places_numerator_and_denominator_on_opposite_sides() {
        let layout = super::layout(r"\frac{x}{y}", 32.0, |s, size, _| s.chars().count() as f32 * size / 2.0);
        assert_eq!(layout.rules.len(), 1);
        assert!(layout.glyphs.iter().all(|glyph| glyph.italic));
        let sum = super::layout("3+5x-2", 32.0, |_, size, _| size * 0.5);
        assert!(sum.glyphs.iter().find(|glyph| glyph.text == "x").unwrap().italic);
        assert!(sum.glyphs.iter().any(|glyph| glyph.text == "−" && !glyph.italic));
        assert!(sum.glyphs.iter().all(|glyph| !glyph.italic || glyph.text == "x"));
        let bar = layout.rules[0][0].y;
        assert!(layout.glyphs[0].at.y + layout.glyphs[0].size < bar);
        assert!(layout.glyphs[1].at.y > bar);
    }
}
