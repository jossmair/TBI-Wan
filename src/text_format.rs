use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Format {
    pub family: Arc<str>,
    pub size: f32,
    pub color: [u8; 3],
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Span {
    pub start: usize,
    pub end: usize,
    pub format: Format,
}

pub enum Change {
    Family(Arc<str>),
    Size(f32),
    Color([u8; 3]),
    Bold(bool),
    Italic(bool),
    Underline(bool),
}

impl Change {
    pub fn apply(&self, format: &mut Format) {
        match self {
            Self::Family(value) => format.family = value.clone(),
            Self::Size(value) => format.size = *value,
            Self::Color(value) => format.color = *value,
            Self::Bold(value) => format.bold = *value,
            Self::Italic(value) => format.italic = *value,
            Self::Underline(value) => format.underline = *value,
        }
    }
}

#[derive(Default)]
pub struct Draft {
    text: String,
    formats: Vec<Option<Format>>,
}

impl Draft {
    pub fn new(text: &str, spans: &[Span]) -> Self {
        let mut spans = spans.iter().peekable();
        let formats = text.char_indices().map(|(byte, _)| {
            while spans.peek().is_some_and(|span| span.end <= byte) {
                spans.next();
            }
            spans.peek().filter(|span| span.start <= byte).map(|span| span.format.clone())
        }).collect();
        Self { text: text.into(), formats }
    }

    pub fn sync(&mut self, text: &str) {
        if self.text == text { return; }
        let mut before = self.text.chars();
        let mut after = text.chars();
        let mut prefix = 0;
        while before.clone().next().is_some_and(|c| Some(c) == after.clone().next()) {
            before.next();
            after.next();
            prefix += 1;
        }
        let suffix = before.clone().rev().zip(after.clone().rev()).take_while(|(a, b)| a == b).count();
        let end = self.formats.len() - suffix;
        let inherited = self.formats.get(if prefix < end || prefix == 0 { prefix } else { prefix - 1 })
            .cloned().flatten();
        let inserted = after.count() - suffix;
        self.formats.splice(prefix..end, std::iter::repeat_n(inherited, inserted));
        self.text = text.into();
    }

    fn characters(&self, a: usize, b: usize) -> std::ops::Range<usize> {
        let first = a.min(b);
        let last = a.max(b);
        let index = |offset| self.text.char_indices().take_while(|(i, _)| *i < offset).count();
        index(first)..index(last)
    }

    pub fn format_at(&self, a: usize, b: usize, default: &Format) -> Format {
        self.formats.get(self.characters(a, b).start).and_then(Option::as_ref).unwrap_or(default).clone()
    }

    pub fn apply(&mut self, a: usize, b: usize, base: &mut Format, change: Change) {
        let selection = self.characters(a, b);
        if selection.is_empty() {
            change.apply(base);
            for format in self.formats.iter_mut().flatten() {
                change.apply(format);
            }
        } else {
            for format in &mut self.formats[selection] {
                change.apply(format.get_or_insert_with(|| base.clone()));
            }
        }
        for format in &mut self.formats {
            if format.as_ref() == Some(base) { *format = None; }
        }
    }

    pub fn spans(&self, limit: usize) -> Vec<Span> {
        let mut result: Vec<Span> = Vec::new();
        for ((start, ch), format) in self.text.char_indices().zip(&self.formats) {
            let end = start + ch.len_utf8();
            if end > limit { break; }
            let Some(format) = format else { continue; };
            if let Some(last) = result.last_mut() && last.end == start && last.format == *format {
                last.end = end;
            } else {
                result.push(Span { start, end, format: format.clone() });
            }
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_only_the_selected_unicode_and_tracks_edits() {
        let mut base = Format { family: "Segoe UI".into(), size: 32.0, color: [0; 3], bold: false, italic: false, underline: false };
        let mut draft = Draft::new("x éclair", &[]);
        draft.apply(2, 4, &mut base, Change::Color([210, 0, 0]));
        draft.apply(2, 4, &mut base, Change::Bold(true));
        draft.sync("ax éclair");
        let spans = draft.spans(30);
        assert_eq!((spans[0].start, spans[0].end), (3, 5));
        assert!(spans[0].format.bold);
        assert_eq!(spans[0].format.color, [210, 0, 0]);
        assert_eq!(base.color, [0; 3]);
        draft.apply(0, 0, &mut base, Change::Color([0, 0, 220]));
        assert_eq!(draft.spans(30)[0].format.color, base.color);
        assert_eq!(base.color, [0, 0, 220]);
    }
}
